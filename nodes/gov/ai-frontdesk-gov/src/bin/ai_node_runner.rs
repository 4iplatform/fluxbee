use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fluxbee_ai_sdk::{
    ai_settings_at, build_model_user_content_parts, build_reply_message_runtime_src,
    build_text_response, capabilities_of, control_request, create_function_calling_model,
    create_llm_client, extract_response_envelope, installation_file_path,
    is_infrastructure_message, is_registration_request, is_vault_secret_changed,
    note_infrastructure_message, registration_request_of,
    resolve_model_input_from_payload_with_options, same_conversation, set_reply_act, AiAccount,
    AiNode, AiProvider, AiSdkError, AiSettings, AiSettingsSource, CapabilityConversation,
    ControlRequest, FunctionCallingConfig, FunctionCallingRunner, FunctionRunInput, FunctionTool,
    FunctionToolDefinition, FunctionToolRegistry, HiveAiConfig, ImmediateConversationMemory,
    LanceDbThreadStateStore, Message, ModelInputOptions, ModelSettings, NodeRuntime, NotRegistered,
    Outbox, ProviderError, RegistrationRequest, RegistrationResult, RuntimeConfig, RuntimeLoad,
    RuntimeLoadSnapshot, TenantSource, ThreadStateStore, UsageRecorder, MSG_PING, MSG_STATUS,
    REGISTRATION_RESULT_MSG,
};
use fluxbee_sdk::identity::{REGISTRATION_STATUS_REGISTERING, REGISTRATION_STATUS_TEMPORARY};
use fluxbee_sdk::managed_control_plane::{
    build_node_status_response_payload, ControlPlaneErrorInfo, ManagedNodeLifecycleState,
};
use fluxbee_sdk::protocol::{
    Destination, Meta, Routing, VaultSecretChangedPayload, VaultSecretInterest, MSG_CONFIG_GET,
    MSG_CONFIG_RESPONSE, MSG_CONFIG_SET, MSG_TTL_EXCEEDED, MSG_UNREACHABLE, SYSTEM_KIND,
};
use fluxbee_sdk::{
    managed_node_name, IdentityError, NodeConfig, NodeUuidMode, OperationalRouteProfile,
    RouteMatch, RouteTarget, RouterDispatcher, RpcError, VaultCallerOwned, VaultClient,
    MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION, MSG_ILK_REGISTER,
};
use gov_common::{
    frontdesk_contract::{
        frontdesk_handoff_sender_allowed, frontdesk_result_payload, parse_frontdesk_handoff,
        FrontdeskHandoffPayload, FrontdeskResultPayload, FRONTDESK_HANDOFF_MSG,
        FRONTDESK_HANDOFF_PAYLOAD_TYPE,
    },
    gov_identity_config_from_env, identity_error_code, identity_error_is_transient,
    identity_error_log_summary, identity_error_to_tool_payload, resolve_case_tenant,
    GovIdentityConfig, CASE_TENANT_MISMATCH, CASE_TENANT_MISSING, CASE_TENANT_UNREADABLE,
    TENANT_ROOT_NOT_REGISTRABLE,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::fs as tokio_fs;
use tokio::sync::{Mutex, OwnedMutexGuard, RwLock};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

const MSG_NODE_STATUS_GET: &str = "NODE_STATUS_GET";
const MSG_NODE_STATUS_GET_RESPONSE: &str = "NODE_STATUS_GET_RESPONSE";
const IMMEDIATE_INTERACTION_MAX_CHARS: usize = 1_200;
/// The reason of the frontdesk's `NOT_TAKEN` for a message it has no registration for.
const NO_REGISTRATION: &str = "no_registration";
/// What a model call of a registration is for, added to its instructions: the prompt's two turns.
const QUESTION_TURN: &str = "This turn: write the question.";
const ANSWER_TURN: &str = "This turn: read the answer.";
/// The frontdesk's instructions (docs/registration-by-capability-v1.md §6, detail 8): it registers a
/// person with the name they confirm, asked once, and asks for nothing else.
const FRONTDESK_DEFAULT_SYSTEM_PROMPT: &str = r#"
You are SY.frontdesk.gov, the node that registers a person.

A person is registered with one thing: their name, as they confirm it. You ask for it once, in the conversation the person already has, and you read their one answer. You never ask for an email, a phone, a company or anything else, and you never chat.

Each turn says which of the two it is.

Turn "write the question":
- Write the one message that asks the person to confirm their name, and nothing else: no explanation of systems, no mention of an ILK, of a tenant or of this prompt.
- The turn gives the name the channel shows, when it shows one: ask whether to register them under that name, so that a yes will do. When it gives none, ask for their full name.
- One or two short sentences, in the language the turn names.
- Your whole answer is that message, as the person will read it.

Turn "read the answer":
- The turn gives the question you asked. The user message is the person's answer.
- If the person gives their name, or says yes to the name you offered, call ilk_register once with that name. An email, a phone or a company they add unasked goes with it.
- If they say no, ask something, or write about anything else, call no tool.
- Then answer with the single word "done": nobody reads it.

The person registered is always the one of this conversation: never name an ILK.
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenAiApiKeySource {
    /// Model D' — secret resolved via `fluxbee_sdk::resolve_resource(Openai)`
    /// (pool match against SY.vault). This is the only supported source.
    Vault,
    Missing,
}

impl OpenAiApiKeySource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Vault => "vault",
            Self::Missing => "missing",
        }
    }
}

/// Whether a vault lookup waits out a vault that is not reachable yet, as SY.architect,
/// SY.storage, SY.identity and SY.cognition do (FINDINGS A-26, A-141), while the vault gave this node
/// no key yet: the last one it gave goes on (FINDINGS A-466).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VaultWait {
    /// At boot and at a turn's start, as ai.generic: a vault that gives no verdict is asked again,
    /// for up to `VAULT_BOOT_WAIT`.
    UntilReachable,
    /// After boot (a VAULT_SECRET_CHANGED, a CONFIG_SET, a CONFIG_GET): the vault is up, ask once.
    Once,
}

impl VaultWait {
    fn for_the_first_key(self) -> Duration {
        match self {
            Self::UntilReachable => fluxbee_sdk::VAULT_BOOT_WAIT,
            Self::Once => Duration::ZERO,
        }
    }
}

fn frontdesk_default_instructions() -> String {
    FRONTDESK_DEFAULT_SYSTEM_PROMPT.trim().to_string()
}

fn frontdesk_default_instructions_snapshot() -> Value {
    json!({
        "source": "inline",
        "value": frontdesk_default_instructions(),
        "trim": true
    })
}

#[derive(Debug, Deserialize)]
struct FrontdeskBootstrapHiveFile {
    hive_id: String,
    /// Where the hive's dist is, and so its installation file (docs/hive-config-update-v1.md §4).
    #[serde(default)]
    dist: Option<FrontdeskDistSection>,
    /// Read as raw YAML: the provider and model are the installation file's once the hive holds
    /// one, and this section is typed only until then (`frontdesk_ai_settings`), so an `ai` no
    /// reader uses any more never stops the frontdesk.
    #[serde(default)]
    ai: Option<serde_yaml::Value>,
}

/// hive.yaml's `dist:` section, as far as the frontdesk needs it.
#[derive(Debug, Default, Deserialize)]
struct FrontdeskDistSection {
    #[serde(default)]
    path: Option<String>,
}

/// The dist root of a hive whose hive.yaml has no `dist.path`.
const DEFAULT_DIST_ROOT: &str = "/var/lib/fluxbee/dist";

#[derive(Debug)]
struct NodeSection {
    name: String,
    version: String,
    router_socket: String,
    uuid_persistence_dir: String,
    config_dir: String,
    dynamic_config_dir: String,
}

/// `runtime.immediate_memory`, the only `runtime` part the frontdesk reads (off in its baked
/// config). Timeouts, workers and queue are the AI runtime's (`RuntimeConfig::default()`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ImmediateMemorySection {
    enabled: bool,
    recent_interactions_max: usize,
    summary_max_chars: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RunnerModelSettings {
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    top_p: Option<f32>,
    #[serde(default)]
    max_output_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct EffectiveConfigDocument {
    #[serde(default)]
    node: Option<EffectiveNodeSection>,
    #[serde(default)]
    behavior: EffectiveBehaviorSection,
    #[serde(default)]
    runtime: Option<EffectiveRuntimeSection>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct EffectiveNodeSection {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    router_socket: Option<String>,
    #[serde(default)]
    uuid_persistence_dir: Option<String>,
    #[serde(default)]
    config_dir: Option<String>,
    #[serde(default)]
    dynamic_config_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct EffectiveBehaviorSection {
    #[serde(default)]
    kind: String,
    /// The frontdesk's own prompt (`materialize_effective_defaults`). Nothing sets it from outside:
    /// the config is baked, and CONFIG_SET refuses every field.
    #[serde(default)]
    instructions: Option<Value>,
    #[serde(default)]
    model_settings: Option<RunnerModelSettings>,
    #[serde(default)]
    base_url: Option<String>,
    /// Whether the model receives images and documents: false for the frontdesk. The same key as
    /// ai.generic's (agent-tools-v1 T9).
    #[serde(default)]
    multimodal: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct EffectiveRuntimeSection {
    #[serde(default)]
    immediate_memory: Option<ImmediateMemorySection>,
}

impl Default for ImmediateMemorySection {
    fn default() -> Self {
        Self {
            enabled: false,
            recent_interactions_max: 10,
            summary_max_chars: 1_600,
        }
    }
}

fn default_version() -> String {
    "0.1.0".to_string()
}

fn default_router_socket() -> String {
    "/var/run/fluxbee/routers".to_string()
}

fn default_state_dir() -> String {
    "/var/lib/fluxbee/state/nodes".to_string()
}

fn default_config_dir() -> String {
    "/etc/fluxbee".to_string()
}

fn default_dynamic_config_dir() -> String {
    "/var/lib/fluxbee/state/ai-nodes".to_string()
}

fn default_multimodal_for_runtime() -> bool {
    false
}

#[derive(Debug, Clone)]
enum NodeBehavior {
    Echo,
    OpenAiChat(OpenAiChatRuntime),
}

#[derive(Debug, Clone)]
struct OpenAiChatRuntime {
    provider: AiProvider,
    model: String,
    instructions: Option<String>,
    model_settings: ModelSettings,
    base_url: Option<String>,
    immediate_memory: ImmediateMemorySection,
    multimodal: bool,
}

struct GenericAiNode {
    node_name: String,
    /// Deterministic self ILK resolved at boot via
    /// `fluxbee_sdk::identity::wait_for_self_system_ilk_id` from identity
    /// SHM (SY.frontdesk.gov is a system node listed in `hive.yaml`, not a
    /// dynamic spawn, so it does NOT use `FLUXBEE_NODE_ILK_ID` like AI.* /
    /// IO.* do). Used as `meta.src_ilk` for outgoing identity / vault calls.
    /// `None` if SHM lookup failed at boot (degraded).
    self_ilk_id: Option<String>,
    behavior: Arc<RwLock<Option<NodeBehavior>>>,
    thread_state_store: Option<Arc<dyn ThreadStateStore>>,
    immediate_memory_store: Option<Arc<ImmediateMemoryStore>>,
    gov_identity: GovIdentityConfig,
    gov_identity_bridge: Option<Arc<dyn IdentityCaller>>,
    /// How `ilk_register` retries a transient failure (`REGISTER_RETRY`).
    register_retry: RegisterRetry,
    /// Where the tenant of a case comes from: the tenant SY.identity holds for its ILK.
    ilk_tenant: IlkTenantLookup,
    /// How a registration reads the identity SHM again while it cannot be read (`SHM_READ_RETRY`).
    shm_read_retry: ShmReadRetry,
    /// Vault accessor over the canonical `Arc<RouterDispatcher>`.
    /// `None` when `self_ilk_id` / hive suffix is missing (degraded boot).
    vault: Option<VaultClient>,
    control_plane: Arc<RwLock<ControlPlaneState>>,
    /// Where each model call's usage record goes (docs/router-stream-v1.md §7.2).
    usage: UsageRecorder,
    /// Its AI runtime's load, which its `NODE_STATUS_GET` answer reports (FINDINGS A-290).
    runtime_load: RuntimeLoad,
    /// The identity SHM's ILKs: who a registration request's sender is, and what its person and
    /// its ED are.
    ilks: IlkListLookup,
    /// An ED's default language, for a registration's question.
    ed_language: EdLanguageLookup,
    /// How a registration's question and its result go out (`RegistrationSend`).
    outbox: Arc<dyn RegistrationSend>,
    /// One turn at a time per person being registered.
    person_gates: PersonGates,
}

/// What the identity SHM says of a case's ILK (`IlkTenantLookup`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum IlkTenantRead {
    /// The region holds the ILK, charged to this tenant.
    Tenant(String),
    /// The region holds SY.identity's own ILK but not this one. Taken as a final answer: mostly
    /// SY.identity has no such ILK, or holds it marked deleted. Two other paths read the same and
    /// are not told apart (FINDINGS A-303): SY.identity's write of the ILK to the region failed (a
    /// full region), or a primary running without its database wrote the region from its
    /// bootstrap store (the root tenant and the system ILKs, no person).
    NotHeld,
    /// The region says nothing of the ILK: it could not be read (SY.identity was writing all of it,
    /// past the reader's 5 ms, or creating it again, or it is gone), or SY.identity had not written
    /// it yet (`ilk_tenant_in_region`). Reading it again may pass (FINDINGS A-303). The reason, for
    /// the log.
    Unreadable(String),
}

/// The tenant SY.identity holds for an ILK. Production reads the identity SHM
/// (`identity_shm_ilk_tenant`); tests stub it.
type IlkTenantLookup = Arc<dyn Fn(&str) -> IlkTenantRead + Send + Sync>;

/// Reads the identity SHM of this node's hive, which SY.identity writes before it answers the
/// ILK_PROVISION that created the temporary ILK.
fn identity_shm_ilk_tenant(node_name: &str) -> IlkTenantLookup {
    let hive_id = node_name
        .split('@')
        .nth(1)
        .map(str::trim)
        .filter(|hive_id| !hive_id.is_empty())
        .map(ToString::to_string);
    let writer_ilk = hive_id
        .as_deref()
        .map(|hive_id| fluxbee_sdk::deterministic_system_ilk_id(&format!("SY.identity@{hive_id}")));
    Arc::new(move |ilk_id: &str| {
        let (Some(hive_id), Some(writer_ilk)) = (hive_id.as_deref(), writer_ilk.as_deref()) else {
            return IlkTenantRead::Unreadable("the node's name names no hive".to_string());
        };
        match fluxbee_sdk::identity::list_ilks_from_hive_id(hive_id) {
            Ok(snapshot) => ilk_tenant_in_region(&snapshot.ilks, ilk_id, writer_ilk),
            Err(err) => IlkTenantRead::Unreadable(err.to_string()),
        }
    })
}

/// What the identity SHM's ILKs say of `ilk_id`. `writer_ilk` is SY.identity's own system ILK on
/// the hive, which SY.identity puts in its store before it first writes the region: a region
/// without it was created again (SY.identity starting with other limits) and not written yet, so
/// an ILK it lacks is unknown there, not absent (FINDINGS A-303). A region with it is taken as
/// SY.identity wrote it, which is not always the whole registry (`IlkTenantRead::NotHeld`).
fn ilk_tenant_in_region(
    ilks: &[fluxbee_sdk::IdentityIlkOption],
    ilk_id: &str,
    writer_ilk: &str,
) -> IlkTenantRead {
    if let Some(ilk) = ilks.iter().find(|ilk| ilk.ilk_id == ilk_id) {
        return IlkTenantRead::Tenant(ilk.tenant_id.clone());
    }
    if ilks.iter().any(|ilk| ilk.ilk_id == writer_ilk) {
        return IlkTenantRead::NotHeld;
    }
    IlkTenantRead::Unreadable(format!(
        "the region does not hold SY.identity's own ILK ({} ILKs): created again, and not written yet",
        ilks.len()
    ))
}

/// How a registration reads the identity SHM again while it cannot be read, before it answers
/// that the tenant of its case is unknown for now (FINDINGS A-303).
#[derive(Debug, Clone, Copy)]
struct ShmReadRetry {
    /// The wait before each read again: one read per wait.
    backoff: &'static [Duration],
}

/// Three reads again, after 50 ms, 200 ms and 500 ms: past a rebuild of the whole region, which up to
/// 0.1.193 held a reader past its 5 ms (FINDINGS A-467), and past its creation again when
/// SY.identity starts with other limits. A region that cannot be
/// read costs 0.75 s and the reads, before the registration's own 8 s (`REGISTER_DEADLINE`): under
/// the 10 s io.api waits for a handoff, which reads it once (its registration takes the tenant the
/// handoff read, `IlkRegisterTool::case_tenant`).
const SHM_READ_RETRY: ShmReadRetry = ShmReadRetry {
    backoff: &[
        Duration::from_millis(50),
        Duration::from_millis(200),
        Duration::from_millis(500),
    ],
};

/// The tenant SY.identity holds for `ilk_id`, from the identity SHM, read again after each of
/// `retry`'s waits while the region says nothing of it (`IlkTenantRead::Unreadable`): a read that
/// failed is no answer about the case (FINDINGS A-303). Each failed read is logged; an answer the
/// region gave is final.
async fn read_ilk_tenant(
    ilk_tenant: &IlkTenantLookup,
    retry: ShmReadRetry,
    ilk_id: &str,
) -> IlkTenantRead {
    let mut reads = 0usize;
    loop {
        let read = ilk_tenant(ilk_id);
        reads += 1;
        let IlkTenantRead::Unreadable(reason) = &read else {
            if reads > 1 {
                tracing::info!(
                    ilk_id,
                    reads,
                    "identity SHM readable again: its answer for the case is taken"
                );
            }
            return read;
        };
        let Some(wait) = retry.backoff.get(reads - 1).copied() else {
            tracing::warn!(
                ilk_id,
                reads,
                reason = %reason,
                "identity SHM unreadable on every read: the tenant of the case is unknown for now, and the answer says a retry may pass"
            );
            return read;
        };
        tracing::warn!(
            ilk_id,
            read = reads,
            retry_in_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
            reason = %reason,
            "identity SHM unreadable: reading it again"
        );
        tokio::time::sleep(wait).await;
    }
}

/// The case's ILK, the message's `src_ilk`, when it has one.
fn case_ilk(src_ilk: Option<&str>) -> Option<&str> {
    src_ilk.map(str::trim).filter(|ilk_id| !ilk_id.is_empty())
}

/// The tenant of a case (`resolve_case_tenant`) from what the identity SHM said of its ILK (`None`:
/// the case has no ILK), checked against the tenant a handoff informed. A region that said nothing
/// is `CASE_TENANT_UNREADABLE`, a failure that may pass, never the final `CASE_TENANT_MISSING`.
fn case_tenant_from_read(
    read: Option<IlkTenantRead>,
    informed_tenant: Option<&str>,
) -> Result<String, &'static str> {
    match read {
        Some(IlkTenantRead::Unreadable(_)) => Err(CASE_TENANT_UNREADABLE),
        Some(IlkTenantRead::Tenant(tenant)) => resolve_case_tenant(Some(&tenant), informed_tenant),
        Some(IlkTenantRead::NotHeld) | None => resolve_case_tenant(None, informed_tenant),
    }
}

/// The tenant of a case from one read of the identity SHM, for what goes on without it: the
/// root-tenant check before a turn, and whom a turn's model calls are charged to. A read that
/// failed is logged and gives no tenant here; a registration reads it again
/// (`case_tenant_to_register`).
fn case_tenant_of(
    ilk_tenant: &IlkTenantLookup,
    src_ilk: Option<&str>,
    informed_tenant: Option<&str>,
) -> Result<String, &'static str> {
    let read = case_ilk(src_ilk).map(|ilk_id| {
        let read = ilk_tenant(ilk_id);
        if let IlkTenantRead::Unreadable(reason) = &read {
            tracing::warn!(
                ilk_id,
                reason = %reason,
                "identity SHM unreadable on one read: the turn goes on without the tenant of the case (a registration reads it again)"
            );
        }
        read
    });
    case_tenant_from_read(read, informed_tenant)
}

/// The tenant a case registers into: as `case_tenant_of`, with the identity SHM read again while
/// it says nothing of the case's ILK (`read_ilk_tenant`, FINDINGS A-303).
async fn case_tenant_to_register(
    ilk_tenant: &IlkTenantLookup,
    retry: ShmReadRetry,
    src_ilk: Option<&str>,
    informed_tenant: Option<&str>,
) -> Result<String, &'static str> {
    let read = match case_ilk(src_ilk) {
        Some(ilk_id) => Some(read_ilk_tenant(ilk_tenant, retry, ilk_id).await),
        None => None,
    };
    case_tenant_from_read(read, informed_tenant)
}

/// The tool's answer when the case has no tenant to register into (none, contradicted, or the
/// root tenant), or its tenant could not be read for now: no ILK_REGISTER is sent and no tenant is
/// created. Only the last may pass (`retryable`, FINDINGS A-303).
fn case_tenant_error_payload(error_code: &str) -> Value {
    let message = if error_code == CASE_TENANT_MISMATCH {
        "the tenant informed with the case is not the tenant of its ILK; nothing was registered"
    } else if error_code == TENANT_ROOT_NOT_REGISTRABLE {
        "the case belongs to the root tenant, where nobody registers; nothing was registered and the ILK stays temporary"
    } else if error_code == CASE_TENANT_UNREADABLE {
        "the tenant of the case could not be read right now (the identity SHM could not be read); nothing was registered, and the same registration again may pass"
    } else {
        "the tenant of the case is unknown (the identity SHM does not hold its ILK, or no tenant for it); nothing was registered and no tenant was created"
    };
    json!({
        "status": "error",
        "error_code": error_code,
        "message": message,
        "retryable": identity_error_is_transient(error_code)
    })
}

fn missing_src_ilk_payload() -> Value {
    json!({
        "status": "error",
        "error_code": "missing_src_ilk",
        "message": "src_ilk is required",
        "retryable": false
    })
}

/// The identity SHM's ILKs, or why they could not be read. Production reads the region of this
/// node's hive (`identity_shm_ilks`); tests give a list.
type IlkListLookup =
    Arc<dyn Fn() -> Result<Vec<fluxbee_sdk::IdentityIlkOption>, String> + Send + Sync>;

/// Reads the identity SHM of this node's hive, whole.
fn identity_shm_ilks(node_name: &str) -> IlkListLookup {
    let hive_id = node_name
        .split('@')
        .nth(1)
        .map(str::trim)
        .filter(|hive_id| !hive_id.is_empty())
        .map(ToString::to_string);
    Arc::new(move || {
        let Some(hive_id) = hive_id.as_deref() else {
            return Err("the node's name names no hive".to_string());
        };
        fluxbee_sdk::identity::list_ilks_from_hive_id(hive_id)
            .map(|snapshot| snapshot.ilks)
            .map_err(|err| err.to_string())
    })
}

/// An ED's default language, from its ILK's entry in the identity SHM. Production reads its
/// person's document in the people folder (`people_folder_language`); tests give one.
type EdLanguageLookup =
    Arc<dyn Fn(&fluxbee_sdk::IdentityIlkOption) -> Option<String> + Send + Sync>;

/// The most bytes of a person's document the frontdesk reads.
const PERSON_DOCUMENT_MAX_BYTES: u64 = 256 * 1024;

/// The default language of the ED `ed`: `personality.primary_language` of its person's document,
/// `person-<uuid>_<hash16>.json` in `people_dir`, the people folder SY.identity writes, named by
/// the ILK's id and its `document_hash` in the identity SHM
/// (docs/digital-executive-v1-stage-2.md §1.2). None when the SHM names no document of it, or the
/// document cannot be read or names no language.
fn ed_language_in(people_dir: &Path, ed: &fluxbee_sdk::IdentityIlkOption) -> Option<String> {
    let names_a_file =
        |text: &str| !text.is_empty() && text.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-');
    let uuid = ed.ilk_id.trim().strip_prefix("ilk:")?.to_ascii_lowercase();
    let hash16 = ed.document_hash.as_deref()?.trim().to_ascii_lowercase();
    if !names_a_file(&uuid) || !names_a_file(&hash16) {
        return None;
    }
    let name = format!("person-{uuid}_{hash16}.json");
    let dir = std::os::fd::OwnedFd::from(fs::File::open(people_dir).ok()?);
    let file = fs::File::from(fluxbee_sdk::blob::safe_fs::open_file_no_follow(&dir, &name).ok()?);
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > PERSON_DOCUMENT_MAX_BYTES {
        return None;
    }
    let mut raw = Vec::new();
    file.take(PERSON_DOCUMENT_MAX_BYTES)
        .read_to_end(&mut raw)
        .ok()?;
    let document: Value = serde_json::from_slice(&raw).ok()?;
    document
        .pointer("/personality/primary_language")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .map(ToString::to_string)
}

/// `EdLanguageLookup` over the people folder of the node's own blob root.
fn people_folder_language() -> EdLanguageLookup {
    let people_dir = fluxbee_sdk::blob::BlobConfig::default()
        .blob_root
        .join("people");
    Arc::new(move |ed: &fluxbee_sdk::IdentityIlkOption| ed_language_in(&people_dir, ed))
}

/// How the frontdesk sends what is no turn's answer: its question into a person's conversation,
/// and a registration's result to an ED that asked. Production sends through its runtime's outbox
/// (`Outbox`), which sends each again for an hour while its node does not take it and says when
/// one is lost (`AiNode::on_lost`); tests keep what was sent.
#[async_trait]
trait RegistrationSend: Send + Sync {
    /// Writes `payload` into `conversation`. Its trace's id, once the router took it.
    async fn ask(
        &self,
        conversation: &CapabilityConversation,
        payload: Value,
    ) -> fluxbee_ai_sdk::Result<String>;

    /// Tells the conscious `ed_node` the `result` of a registration it asked for. Its trace's id.
    async fn tell(
        &self,
        ed_node: &str,
        result: &RegistrationResult,
        payload: Value,
    ) -> fluxbee_ai_sdk::Result<String>;
}

#[async_trait]
impl RegistrationSend for Outbox {
    async fn ask(
        &self,
        conversation: &CapabilityConversation,
        payload: Value,
    ) -> fluxbee_ai_sdk::Result<String> {
        self.send_into(conversation, payload).await
    }

    async fn tell(
        &self,
        ed_node: &str,
        result: &RegistrationResult,
        payload: Value,
    ) -> fluxbee_ai_sdk::Result<String> {
        self.send_registration_result(ed_node, result, payload)
            .await
    }
}

/// One turn at a time per person: a request for a person, that person's answer and word of a lost
/// question never run at once.
#[derive(Default)]
struct PersonGates(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl PersonGates {
    async fn hold(&self, person: &str) -> OwnedMutexGuard<()> {
        let gate = {
            let mut gates = self.0.lock().await;
            gates
                .entry(person.trim().to_ascii_lowercase())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        gate.lock_owned().await
    }
}

/// A registration the frontdesk runs (docs/registration-by-capability-v1.md §6): one per person,
/// kept under `registration_key` from the request that started it to its ending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Registration {
    /// The conversation the person was asked in: the first request's.
    conversation: CapabilityConversation,
    /// The question the frontdesk asked there: the model reads the person's answer with it.
    question: String,
    /// Every request that asked for the person, the first one first: each one's ED is told how
    /// the registration ends.
    askers: Vec<RegistrationRequest>,
}

/// Where a person's registration is kept: beside the handoff's state, which is under the ILK
/// itself.
fn registration_key(person: &str) -> String {
    format!("registration:{person}")
}

/// How a person's answer was read (`GenericAiNode::read_answer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnswerRead {
    /// `ilk_register` registered the person.
    Registered,
    /// The person gave no name: they said no, or wrote of something else.
    NotGiven,
    /// It could not be carried through: the model failed, or the registration did.
    Failed,
}

/// Whether the router brought `msg` here because its writer is being registered: its entry in
/// the message's trace says so (docs/registration-by-capability-v1.md §3).
fn brought_as_registering(msg: &Message) -> bool {
    fluxbee_sdk::message_trace::entries(msg.meta.context.as_ref())
        .iter()
        .any(|entry| {
            entry
                .act
                .iter()
                .any(|word| word == fluxbee_sdk::message_trace::ACT_REGISTERING)
        })
}

/// The frontdesk's `NOT_TAKEN` for a message it has no registration for
/// (docs/registration-by-capability-v1.md §6, detail 2): `goes_again` gives it back for the
/// moment, so its IO node sends it again and the router takes it to the node it named; otherwise
/// it is refused for good. None for a message that takes no such answer
/// (`may_answer_not_taken`).
fn not_taken(msg: &Message, goes_again: bool, detail: &str) -> Option<Message> {
    fluxbee_sdk::rpc::may_answer_not_taken(msg)
        .then(|| fluxbee_sdk::rpc::build_not_taken("", msg, NO_REGISTRATION, goes_again, detail))
}

/// Whether `lost` is the question of `registration`: the message written into its conversation.
fn is_question_of(lost: &Message, registration: &Registration) -> bool {
    matches!(
        &lost.routing.dst,
        Destination::Unicast(node) if *node == registration.conversation.io_node
    ) && lost.meta.thread_id.as_deref() == Some(registration.conversation.thread_id.as_str())
}

/// How the frontdesk asks SY.identity: through the router in production (`GovIdentityBridge`);
/// tests script its answers.
#[async_trait]
trait IdentityCaller: Send + Sync {
    /// SY.identity's `status:"ok"` answer to `action`, or why there is none.
    async fn call_ok(
        &self,
        identity: &GovIdentityConfig,
        action: &str,
        payload: Value,
    ) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError>;
}

struct GovIdentityBridge {
    dispatcher: Arc<RouterDispatcher>,
}

#[async_trait]
impl IdentityCaller for GovIdentityBridge {
    async fn call_ok(
        &self,
        identity: &GovIdentityConfig,
        action: &str,
        payload: Value,
    ) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError> {
        let started = tokio::time::Instant::now();
        let first = self
            .send_action_once(&identity.target, action, payload.clone(), identity.timeout)
            .await;
        // One retry on the fallback target when the target is not the identity primary or is not
        // on the router. The fallback's reply goes through the same status check as the first one.
        // It gets what the first send left of `identity.timeout`, which bounds the whole call.
        let use_fallback = match &first {
            Ok(out) => {
                out.payload.get("status").and_then(Value::as_str) == Some("error")
                    && out.payload.get("error_code").and_then(Value::as_str) == Some("NOT_PRIMARY")
            }
            Err(IdentityError::Unreachable { reason, .. }) => reason == "NODE_NOT_FOUND",
            Err(_) => false,
        };
        let left = identity.timeout.saturating_sub(started.elapsed());
        let reply = match identity.fallback_target.as_deref() {
            Some(fallback)
                if use_fallback
                    && !fallback.trim().is_empty()
                    && fallback != identity.target
                    && !left.is_zero() =>
            {
                self.send_action_once(fallback, action, payload, left).await
            }
            _ => first,
        };
        identity_reply_outcome(action, reply?)
    }
}

impl GovIdentityBridge {
    fn new(dispatcher: Arc<RouterDispatcher>) -> Self {
        Self { dispatcher }
    }

    async fn send_action_once(
        &self,
        target: &str,
        action: &str,
        payload: Value,
        timeout: Duration,
    ) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError> {
        let trace_id = Uuid::new_v4().to_string();
        let req = Message {
            routing: Routing {
                src: String::new(),
                src_l2_name: None,
                dst: Destination::Unicast(target.to_string()),
                ttl: 16,
                trace_id: trace_id.clone(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(action.to_string()),
                ..Meta::default()
            },
            payload,
        };
        let expected_msg = format!("{action}_RESPONSE");
        let matcher = fluxbee_sdk::PendingMatcher::new(
            vec![fluxbee_sdk::RouteMatch::exact(SYSTEM_KIND, &expected_msg)],
            vec![
                fluxbee_sdk::RouteMatch::exact(SYSTEM_KIND, MSG_UNREACHABLE),
                fluxbee_sdk::RouteMatch::exact(SYSTEM_KIND, MSG_TTL_EXCEEDED),
            ],
            vec![fluxbee_sdk::RouteMatch::any_msg_type(SYSTEM_KIND)],
        );
        let labels = fluxbee_sdk::RpcRequestLabels::new(target, action, expected_msg.clone());
        let msg = self
            .dispatcher
            .send_with_matcher(req, matcher, labels, timeout)
            .await
            .map_err(map_rpc_error_to_identity)?;
        Self::parse_identity_reply(msg, &expected_msg, target, trace_id)
    }

    fn parse_identity_reply(
        msg: Message,
        expected_msg: &str,
        target: &str,
        trace_id: String,
    ) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError> {
        if msg.meta.msg.as_deref() == Some(expected_msg) {
            return Ok(fluxbee_sdk::IdentitySystemResult {
                payload: msg.payload,
                effective_target: target.to_string(),
                trace_id,
            });
        }
        if msg.meta.msg.as_deref() == Some(MSG_UNREACHABLE) {
            let original_dst = msg
                .payload
                .get("original_dst")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let reason = msg
                .payload
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            return Err(IdentityError::Unreachable {
                reason: reason.to_string(),
                original_dst: original_dst.to_string(),
            });
        }
        if msg.meta.msg.as_deref() == Some(MSG_TTL_EXCEEDED) {
            let original_dst = msg
                .payload
                .get("original_dst")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let last_hop = msg
                .payload
                .get("last_hop")
                .and_then(Value::as_str)
                .unwrap_or_default();
            return Err(IdentityError::TtlExceeded {
                original_dst: original_dst.to_string(),
                last_hop: last_hop.to_string(),
            });
        }
        Err(IdentityError::InvalidResponse(format!(
            "invalid identity response: expected {expected_msg} trace_id={trace_id}, got msg={:?}",
            msg.meta.msg
        )))
    }
}

/// SY.identity answered: `status:"ok"` is the success; any other status is a rejection carrying
/// SY.identity's own `error_code` verbatim, so the caller classifies the code instead of guessing
/// it from text.
fn identity_reply_outcome(
    action: &str,
    out: fluxbee_sdk::IdentitySystemResult,
) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError> {
    if out.payload.get("status").and_then(Value::as_str) == Some("ok") {
        return Ok(out);
    }
    Err(IdentityError::SystemRejected {
        action: action.to_string(),
        error_code: out
            .payload
            .get("error_code")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN")
            .to_string(),
        message: out
            .payload
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("identity returned non-ok status")
            .to_string(),
    })
}

/// Same mapping as SY.orchestrator's identity calls.
fn map_rpc_error_to_identity(err: RpcError) -> IdentityError {
    match err {
        RpcError::Node(err) => IdentityError::Node(err),
        RpcError::Unreachable {
            reason,
            original_dst,
        } => IdentityError::Unreachable {
            reason,
            original_dst,
        },
        RpcError::TtlExceeded {
            original_dst,
            last_hop,
        } => IdentityError::TtlExceeded {
            original_dst,
            last_hop,
        },
        RpcError::Timeout {
            trace_id,
            target,
            request_msg,
            timeout_ms,
            ..
        } => IdentityError::ActionTimeout {
            action: request_msg,
            trace_id,
            target,
            timeout_ms,
        },
        RpcError::InvalidRequest(message) => IdentityError::InvalidRequest(message),
        other => IdentityError::InvalidResponse(other.to_string()),
    }
}

fn identity_bridge_missing() -> IdentityError {
    IdentityError::InvalidRequest("identity bridge not initialized".to_string())
}

#[derive(Debug, Clone, Deserialize)]
struct IlkRegisterIdentityCandidate {
    name: String,
    /// What the person typed, when they gave one: a registration asks for the name alone
    /// (docs/registration-by-capability-v1.md §6, detail 8). A handoff brings its own.
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    company_name: Option<String>,
    /// Free-form extras (structured data Cloud supplies for a human). Stored verbatim into the
    /// ilk's free-form JSONB `identification.attributes` — future ad-hoc fields go here.
    #[serde(default)]
    attributes: Option<Value>,
}

/// What the LLM (or the handoff path) passes: the person's data only. No ILK: the tool acts on the
/// case's own (`IlkRegisterTool::scoped_src_ilk`). No tenant: it is the case's, never the person's.
#[derive(Debug, Clone, Deserialize)]
struct IlkRegisterArgs {
    identity_candidate: IlkRegisterIdentityCandidate,
}

#[derive(Clone)]
struct IlkRegisterTool {
    /// The case's own ILK, the message's `src_ilk`: the only ILK the tool registers, never one the
    /// model names. Without one (a sender with no ILK) it registers nobody.
    scoped_src_ilk: Option<String>,
    /// The tenant of the case a `frontdesk_handoff` already read from the identity SHM and checked
    /// against the tenant it informed (`case_tenant_to_register`): the tool registers into it and
    /// reads the region no more, so a handoff spends one `SHM_READ_RETRY` before its
    /// `REGISTER_DEADLINE` (FINDINGS A-303). `None` in a registration's turn, where the tool
    /// reads it.
    case_tenant: Option<String>,
    /// The email an IO node vouched for in a handoff of this case
    /// (docs/control-path-hardening-v1.md §7). `None` in a registration's turn, where the tool
    /// reads the one the case keeps (`read_vouched_email`). An email the person typed is only
    /// ever a claim (`person_identification`).
    vouched_email: Option<String>,
    /// Where the case's vouched email waits between turns. The tool reads it there and forgets it
    /// once the case registers.
    thread_state_store: Option<Arc<dyn ThreadStateStore>>,
    ilk_tenant: IlkTenantLookup,
    /// How the tenant of the case is read again while the identity SHM cannot be read.
    shm_retry: ShmReadRetry,
    identity: GovIdentityConfig,
    bridge: Option<Arc<dyn IdentityCaller>>,
    retry: RegisterRetry,
    /// Where a registration's turn keeps the answer of its registration attempt
    /// (`BehaviorContext`), one per turn; `None` for the handoff, which reads the answer itself.
    turn_answer: Option<RegisterAnswerSlot>,
}

/// How `ilk_register` retries an `ILK_REGISTER` that failed for a reason that may pass
/// (`identity_error_is_transient`: SY.identity did not answer, or it is not the primary or cannot
/// write yet, as while a deploy restarts it; FINDINGS A-216), all within one deadline.
#[derive(Debug, Clone, Copy)]
struct RegisterRetry {
    /// The wait before each retry: one retry per wait.
    backoff: &'static [Duration],
    /// Every attempt, the waits between them included, ends this long after the first began: an
    /// attempt's timeout is the identity's (`GOV_IDENTITY_TIMEOUT_MS`, 10 s) or the time left,
    /// whichever is less.
    deadline: Duration,
    /// No retry starts with less time than this left before the deadline.
    min_attempt: Duration,
}

/// The deadline of a registration's attempts: under the 10 s io.api waits for a handoff's answer,
/// so the frontdesk answers before the IO node gives up.
const REGISTER_DEADLINE: Duration = Duration::from_secs(8);

/// Three retries, after 0.5 s, 1 s and 2 s, while 1 s is left before `REGISTER_DEADLINE`: when
/// SY.identity answers at once, the last starts 3.5 s after the first attempt; one that does not
/// answer costs the deadline, never more.
const REGISTER_RETRY: RegisterRetry = RegisterRetry {
    backoff: &[
        Duration::from_millis(500),
        Duration::from_secs(1),
        Duration::from_secs(2),
    ],
    deadline: REGISTER_DEADLINE,
    min_attempt: Duration::from_secs(1),
};

impl RegisterRetry {
    /// The wait before one more attempt, after `attempts` that failed for a transient reason, the
    /// last ending `elapsed` after the first began; `None` when the waits ran out or the attempt
    /// would start with less than `min_attempt` left.
    fn wait_before_retry(&self, attempts: usize, elapsed: Duration) -> Option<Duration> {
        let wait = *self.backoff.get(attempts.checked_sub(1)?)?;
        let left = self.deadline.checked_sub(elapsed + wait)?;
        (left >= self.min_attempt).then_some(wait)
    }

    /// The timeout of an attempt that starts `elapsed` after the first: the identity's, or the
    /// time left before the deadline, whichever is less; never zero, which the dispatcher would
    /// take for its 5 s default.
    fn attempt_timeout(&self, identity_timeout: Duration, elapsed: Duration) -> Duration {
        identity_timeout
            .min(self.deadline.saturating_sub(elapsed))
            .max(Duration::from_millis(1))
    }
}

#[derive(Debug, Default)]
struct BehaviorContext {
    thread_id: Option<String>,
    src_ilk: Option<String>,
    trace_id: Option<String>,
    /// The answer of the registration `ilk_register` attempted in this message's tool loop, if it
    /// attempted one: the `ILK_REGISTER` it sent, or the tenant of the case it could not register
    /// into. The turn's result comes from its own attempt, and a later call in the turn gets it
    /// again instead of attempting another (FINDINGS A-216).
    register_answer: RegisterAnswerSlot,
}

/// Where a registration's turn keeps the answer of its one registration attempt.
type RegisterAnswerSlot = Arc<std::sync::Mutex<Option<Value>>>;

impl BehaviorContext {
    /// The context of the turn `msg` starts: its thread, its writer and its trace.
    fn of(msg: &Message) -> Self {
        Self {
            thread_id: extract_thread_id(msg),
            src_ilk: extract_src_ilk(msg),
            trace_id: Some(msg.routing.trace_id.clone()),
            register_answer: RegisterAnswerSlot::default(),
        }
    }

    /// The answer of the registration this turn attempted, if it attempted one.
    fn registration(&self) -> Option<Value> {
        self.register_answer.lock().ok()?.clone()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FrontdeskThreadState {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    collected: FrontdeskCollectedState,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    registration_status: Option<String>,
    #[serde(default)]
    register_attempted: bool,
    #[serde(default)]
    register_error: Option<FrontdeskRegisterErrorState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FrontdeskCollectedState {
    #[serde(default)]
    name: Option<String>,
    /// Only ever claimed, wherever it came from: the LLM writes this state, so an email here is
    /// never registered as vouched.
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    company_name: Option<String>,
    #[serde(default)]
    attributes: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct FrontdeskRegisterErrorState {
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PersistedImmediateMemoryRecord {
    #[serde(default)]
    summary: Option<fluxbee_ai_sdk::ConversationSummary>,
    #[serde(default)]
    recent_interactions: Vec<fluxbee_ai_sdk::ImmediateInteraction>,
    updated_at: String,
}

#[derive(Debug, Clone)]
struct ImmediateMemoryStore {
    root_dir: PathBuf,
    key_gates: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl ImmediateMemoryStore {
    fn path_for_node(state_dir: &std::path::Path, node_name: &str) -> PathBuf {
        state_dir
            .join("ai-nodes")
            .join(sanitize_storage_key(node_name))
            .join("immediate-memory")
    }

    fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
            key_gates: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn root_dir(&self) -> &std::path::Path {
        &self.root_dir
    }

    fn records_dir(&self) -> PathBuf {
        self.root_dir.join("threads")
    }

    fn key_file_path(&self, key: &str) -> PathBuf {
        self.records_dir()
            .join(format!("{}.json", sanitize_storage_key(key)))
    }

    async fn ensure_ready(&self) -> fluxbee_ai_sdk::Result<()> {
        tokio_fs::create_dir_all(self.records_dir())
            .await
            .map_err(|err| {
                fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                    "immediate memory init failed: {err}"
                ))
            })?;
        Ok(())
    }

    async fn lock_key(&self, key: &str) -> OwnedMutexGuard<()> {
        let safe = sanitize_storage_key(key);
        let gate = {
            let mut gates = self.key_gates.lock().await;
            gates
                .entry(safe)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        gate.lock_owned().await
    }

    async fn get(
        &self,
        key: &str,
    ) -> fluxbee_ai_sdk::Result<Option<PersistedImmediateMemoryRecord>> {
        if key.trim().is_empty() {
            return Ok(None);
        }
        let _guard = self.lock_key(key).await;
        let path = self.key_file_path(key);
        let raw = match tokio_fs::read_to_string(&path).await {
            Ok(v) => v,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                    "immediate memory read failed: {err}"
                )))
            }
        };
        let parsed = serde_json::from_str::<PersistedImmediateMemoryRecord>(&raw)?;
        Ok(Some(parsed))
    }

    async fn put(
        &self,
        key: &str,
        record: &PersistedImmediateMemoryRecord,
    ) -> fluxbee_ai_sdk::Result<()> {
        if key.trim().is_empty() {
            return Ok(());
        }
        let _guard = self.lock_key(key).await;
        self.ensure_ready().await?;
        let path = self.key_file_path(key);
        let raw = serde_json::to_string_pretty(record)?;
        tokio_fs::write(path, raw).await.map_err(|err| {
            fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                "immediate memory write failed: {err}"
            ))
        })?;
        Ok(())
    }
}

/// The frontdesk's lifecycle is the SDK's managed one: CONFIGURED when its AI key resolves (the
/// conversation runs), UNCONFIGURED without one, FAILED_CONFIG when its baked AI runtime cannot be
/// built (`ai` settings it cannot use: docs/hive-config-update-v1.md §4). The deterministic handoff
/// works in all three.
type NodeLifecycleState = ManagedNodeLifecycleState;

#[derive(Debug)]
struct ControlPlaneState {
    current_state: NodeLifecycleState,
    config_source: &'static str,
    effective_config: Option<Value>,
    schema_version: u32,
    config_version: u64,
    /// Why the conversation is off: `missing_secret` (UNCONFIGURED) or `invalid_ai_config`
    /// (FAILED_CONFIG). `None` while CONFIGURED.
    last_error: Option<ControlPlaneErrorInfo>,
}

impl Default for ControlPlaneState {
    fn default() -> Self {
        Self {
            current_state: NodeLifecycleState::Unconfigured,
            config_source: "none",
            effective_config: None,
            schema_version: 0,
            config_version: 0,
            last_error: None,
        }
    }
}

/// UNCONFIGURED: SY.vault has no usable key for the hive's provider.
fn missing_secret_error(provider: AiProvider) -> ControlPlaneErrorInfo {
    ControlPlaneErrorInfo {
        code: "missing_secret".to_string(),
        message: format!(
            "AI key not resolved from SY.vault; degraded (the deterministic handoff still works). Load resource_type={provider} in SY.vault."
        ),
    }
}

/// FAILED_CONFIG: the baked AI runtime cannot be built from the hive's `ai` settings: the
/// installation file, or hive.yaml while the hive holds none (docs/hive-config-update-v1.md §4).
fn invalid_ai_config_error(reason: &str) -> ControlPlaneErrorInfo {
    ControlPlaneErrorInfo {
        code: "invalid_ai_config".to_string(),
        message: format!(
            "the AI runtime cannot be built from the hive's ai settings (the installation file, or hive.yaml while the hive holds none; the deterministic handoff still works): {reason}"
        ),
    }
}

#[async_trait]
impl AiNode for GenericAiNode {
    async fn on_message(&self, msg: Message) -> fluxbee_ai_sdk::Result<Option<Message>> {
        if is_vault_secret_changed(&msg) {
            self.handle_vault_secret_changed(&msg).await;
            return Ok(None);
        }
        if is_control_plane(&msg) {
            return self.handle_control_plane(msg).await;
        }
        if !msg.meta.msg_type.eq_ignore_ascii_case("user") {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                src_l2_name = ?msg.routing.src_l2_name,
                msg_type = %msg.meta.msg_type,
                "frontdesk: not a message it takes (refused)"
            );
            return Ok(not_taken(
                &msg,
                false,
                "the frontdesk takes a registration's messages only",
            ));
        }
        // A registration has two ways in. A `frontdesk_handoff` brings a person's data already
        // vouched for and registers in code, with no model: it runs whatever the state of the
        // node's AI, since a Cloud register_human cannot depend on a model being set up. A door's
        // `registration_request` starts the registration that asks the person their name
        // (docs/registration-by-capability-v1.md §6). Anything else is a person's message.
        if let Some(handoff) = parse_frontdesk_handoff(msg.meta.msg.as_deref(), &msg.payload) {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                operation = %handoff.operation,
                "frontdesk: structured handoff → deterministic path (no LLM required)"
            );
            let ctx = BehaviorContext::of(&msg);
            return Ok(Some(
                self.handle_frontdesk_handoff(&msg, &ctx, handoff).await?,
            ));
        }
        // A message that claims to be a handoff (its mark, or its payload type) but is none is no
        // registration's message either. Surface it loudly, else a producer that forgot the mark
        // or got the shape wrong would only read a refusal.
        let claims_handoff = msg.meta.msg.as_deref() == Some(FRONTDESK_HANDOFF_MSG)
            || msg.payload.get("type").and_then(Value::as_str)
                == Some(FRONTDESK_HANDOFF_PAYLOAD_TYPE);
        if claims_handoff {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                meta_msg = ?msg.meta.msg,
                payload_keys = ?msg
                    .payload
                    .as_object()
                    .map(|o| o.keys().cloned().collect::<Vec<_>>()),
                "frontdesk: not a handoff (it needs meta.msg frontdesk_handoff and the handoff shape)"
            );
        }
        if is_registration_request(&msg) {
            self.take_registration_request(&msg).await;
            return Ok(None);
        }
        Ok(self.take_person_message(&msg).await)
    }

    /// A message the frontdesk sent never reached its node (docs/registration-by-capability-v1.md
    /// §6, detail 3). When it is a registration's question, nobody asked the person anything: the
    /// registration ends as never asked. A result an ED never got is only said: its registration
    /// is over.
    async fn on_lost(&self, lost: Message, why: &str) {
        if lost.meta.msg.as_deref() == Some(REGISTRATION_RESULT_MSG) {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %lost.routing.trace_id,
                dst_ilk = ?lost.meta.dst_ilk,
                why,
                "frontdesk: a registration's result never reached its ED"
            );
            return;
        }
        let Some(person) = lost
            .meta
            .dst_ilk
            .as_deref()
            .map(str::trim)
            .filter(|person| !person.is_empty())
        else {
            return;
        };
        let _gate = self.person_gates.hold(person).await;
        let registration = match self.load_registration(person).await {
            Ok(Some(registration)) if is_question_of(&lost, &registration) => registration,
            _ => return,
        };
        tracing::warn!(
            node_name = %self.node_name,
            trace_id = %lost.routing.trace_id,
            person = %person,
            io_node = %registration.conversation.io_node,
            why,
            "frontdesk: its question never reached the person: the registration ends as never asked"
        );
        self.end_not_registered(person, &registration, NotRegistered::NeverAsked, None)
            .await;
    }
}

impl GenericAiNode {
    /// One model call of a registration: `turn` says which of the prompt's two it is
    /// (`QUESTION_TURN`, `ANSWER_TURN` and what it adds), after the node's instructions. With
    /// `tools` it is a tool loop, whose text nobody reads; without, the text the model wrote.
    async fn run_ai_chat(
        &self,
        openai: &OpenAiChatRuntime,
        turn: &str,
        input: String,
        input_parts: Option<Vec<fluxbee_ai_sdk::ModelContentPart>>,
        ctx: &BehaviorContext,
        tool_registry: FunctionToolRegistry,
    ) -> fluxbee_ai_sdk::Result<String> {
        let instructions = Some(match openai.instructions.as_deref() {
            Some(instructions) => format!("{instructions}\n\n{turn}"),
            None => turn.to_string(),
        });
        let api_key = self
            .resolve_ai_api_key(openai.provider)
            .await
            .ok_or_else(|| fluxbee_ai_sdk::errors::AiSdkError::MissingKey {
                provider: openai.provider,
                reason: format!(
                    "SY.vault has no key of resource_type {} for the frontdesk",
                    openai.provider
                ),
            })?;
        let account = self.usage_account(ctx);
        let client = create_llm_client(
            openai.provider,
            api_key.clone(),
            openai.base_url.clone(),
            account.clone(),
        );
        if !tool_registry.definitions().is_empty() {
            let model = create_function_calling_model(
                openai.provider,
                api_key,
                openai.base_url.clone(),
                openai.model.clone(),
                instructions,
                openai.model_settings.clone(),
                account,
            );
            let runner = FunctionCallingRunner::new(FunctionCallingConfig::default());
            let immediate_memory = self.load_immediate_memory_for_input(openai, ctx).await;
            let run_input = self.build_function_run_input(
                input.clone(),
                input_parts.clone(),
                ctx,
                openai,
                immediate_memory,
            );
            let result = runner
                .run_with_input(model.as_ref(), &tool_registry, run_input)
                .await?;
            let text = result.final_assistant_text.unwrap_or_default();
            self.persist_immediate_turn(openai, ctx, &input, &text)
                .await;
            return Ok(text);
        }

        let current_user_input = input.clone();
        let req = fluxbee_ai_sdk::llm::LlmRequest {
            model: openai.model.clone(),
            system: instructions,
            input,
            input_parts,
            output_schema: None,
            max_output_tokens: None,
            model_settings: Some(openai.model_settings.clone()),
        };
        let response = fluxbee_ai_sdk::llm::LlmClient::generate(client.as_ref(), req).await?;
        self.persist_immediate_turn(openai, ctx, &current_user_input, &response.content)
            .await;
        Ok(response.content)
    }

    fn build_function_run_input(
        &self,
        input: String,
        input_parts: Option<Vec<fluxbee_ai_sdk::ModelContentPart>>,
        ctx: &BehaviorContext,
        openai: &OpenAiChatRuntime,
        immediate_memory: Option<ImmediateConversationMemory>,
    ) -> FunctionRunInput {
        if !openai.immediate_memory.enabled {
            return FunctionRunInput {
                current_user_message: input,
                current_user_parts: input_parts,
                immediate_memory: None,
            };
        }
        FunctionRunInput {
            current_user_message: input,
            current_user_parts: input_parts,
            immediate_memory: immediate_memory.or_else(|| {
                Some(ImmediateConversationMemory {
                    thread_id: ctx.thread_id.clone(),
                    scope_id: ctx.src_ilk.clone(),
                    summary: None,
                    recent_interactions: Vec::new(),
                    active_operations: Vec::new(),
                })
            }),
        }
    }

    async fn load_immediate_memory_for_input(
        &self,
        openai: &OpenAiChatRuntime,
        ctx: &BehaviorContext,
    ) -> Option<ImmediateConversationMemory> {
        if !openai.immediate_memory.enabled {
            return None;
        }
        let src_ilk = ctx.src_ilk.as_deref()?;
        let store = self.immediate_memory_store.as_ref()?;
        let record = match store.get(src_ilk).await {
            Ok(value) => value,
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    src_ilk = %src_ilk,
                    thread_id = ?ctx.thread_id,
                    error = %err,
                    "immediate memory get failed; continuing without persisted context"
                );
                None
            }
        };

        let (summary, recent_interactions) = if let Some(mut record) = record {
            record.summary = record
                .summary
                .map(|summary| trim_summary(summary, openai.immediate_memory.summary_max_chars));
            record.recent_interactions = prune_recent_interactions(
                record.recent_interactions,
                openai.immediate_memory.recent_interactions_max,
            );
            tracing::debug!(
                node_name = %self.node_name,
                src_ilk = %src_ilk,
                thread_id = ?ctx.thread_id,
                memory_hit = true,
                recent_interactions = record.recent_interactions.len(),
                recent_interactions_max = openai.immediate_memory.recent_interactions_max,
                summary_max_chars = openai.immediate_memory.summary_max_chars,
                summary_refresh_status = "not_implemented_v1",
                "immediate memory loaded"
            );
            (record.summary, record.recent_interactions)
        } else {
            tracing::debug!(
                node_name = %self.node_name,
                src_ilk = %src_ilk,
                thread_id = ?ctx.thread_id,
                memory_hit = false,
                recent_interactions_max = openai.immediate_memory.recent_interactions_max,
                summary_max_chars = openai.immediate_memory.summary_max_chars,
                summary_refresh_status = "not_implemented_v1",
                "immediate memory loaded"
            );
            (None, Vec::new())
        };

        Some(ImmediateConversationMemory {
            thread_id: ctx.thread_id.clone(),
            scope_id: ctx.src_ilk.clone(),
            summary,
            recent_interactions,
            active_operations: Vec::new(),
        })
    }

    async fn persist_immediate_turn(
        &self,
        openai: &OpenAiChatRuntime,
        ctx: &BehaviorContext,
        user_input: &str,
        assistant_output: &str,
    ) {
        if !openai.immediate_memory.enabled {
            return;
        }
        let Some(src_ilk) = ctx.src_ilk.as_deref() else {
            return;
        };
        let Some(store) = self.immediate_memory_store.as_ref() else {
            return;
        };

        let mut record = match store.get(src_ilk).await {
            Ok(Some(record)) => record,
            Ok(None) => PersistedImmediateMemoryRecord::default(),
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    src_ilk = %src_ilk,
                    thread_id = ?ctx.thread_id,
                    error = %err,
                    "immediate memory get-before-put failed; skipping persistence"
                );
                return;
            }
        };
        record.summary = record
            .summary
            .map(|summary| trim_summary(summary, openai.immediate_memory.summary_max_chars));
        record
            .recent_interactions
            .push(fluxbee_ai_sdk::ImmediateInteraction {
                role: fluxbee_ai_sdk::ImmediateRole::User,
                kind: fluxbee_ai_sdk::ImmediateInteractionKind::Text,
                content: trim_chars(user_input, IMMEDIATE_INTERACTION_MAX_CHARS),
            });
        record
            .recent_interactions
            .push(fluxbee_ai_sdk::ImmediateInteraction {
                role: fluxbee_ai_sdk::ImmediateRole::Assistant,
                kind: fluxbee_ai_sdk::ImmediateInteractionKind::Text,
                content: trim_chars(assistant_output, IMMEDIATE_INTERACTION_MAX_CHARS),
            });
        record.recent_interactions = prune_recent_interactions(
            record.recent_interactions,
            openai.immediate_memory.recent_interactions_max,
        );
        record.updated_at = chrono::Utc::now().to_rfc3339();

        if let Err(err) = store.put(src_ilk, &record).await {
            tracing::warn!(
                node_name = %self.node_name,
                src_ilk = %src_ilk,
                thread_id = ?ctx.thread_id,
                error = %err,
                "immediate memory put failed; continuing without persistence"
            );
        } else {
            tracing::debug!(
                node_name = %self.node_name,
                src_ilk = %src_ilk,
                thread_id = ?ctx.thread_id,
                persisted_recent_interactions = record.recent_interactions.len(),
                recent_interactions_max = openai.immediate_memory.recent_interactions_max,
                summary_refresh_status = "not_implemented_v1",
                "immediate memory persisted"
            );
        }
    }

    /// `ilk_register` for a registration's turn: the tenant is the ILK's alone, read by the tool.
    /// An email the person types is a claim; one an earlier handoff vouched for comes from the
    /// case's own record (`read_vouched_email`). The turn keeps its registration's answer: the
    /// turn's result, and one ILK_REGISTER per turn.
    fn register_tool(&self, ctx: &BehaviorContext) -> IlkRegisterTool {
        IlkRegisterTool {
            scoped_src_ilk: ctx.src_ilk.clone(),
            case_tenant: None,
            vouched_email: None,
            thread_state_store: self.thread_state_store.clone(),
            ilk_tenant: self.ilk_tenant.clone(),
            shm_retry: self.shm_read_retry,
            identity: self.gov_identity.clone(),
            bridge: self.gov_identity_bridge.clone(),
            retry: self.register_retry,
            turn_answer: Some(ctx.register_answer.clone()),
        }
    }

    /// The email an earlier handoff of the case vouched for (`read_vouched_email`).
    async fn load_vouched_email(
        &self,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<Option<String>> {
        let (Some(store), Some(src_ilk)) = (&self.thread_state_store, ctx.src_ilk.as_deref())
        else {
            return Ok(None);
        };
        read_vouched_email(store.as_ref(), src_ilk).await
    }

    async fn store_vouched_email(
        &self,
        ctx: &BehaviorContext,
        email: &str,
    ) -> fluxbee_ai_sdk::Result<()> {
        let (Some(store), Some(src_ilk)) = (&self.thread_state_store, ctx.src_ilk.as_deref())
        else {
            return Ok(());
        };
        store
            .put(&vouched_email_key(src_ilk), json!({ "email": email }), None)
            .await
    }

    async fn load_frontdesk_thread_state(
        &self,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<Option<FrontdeskThreadState>> {
        let (Some(store), Some(src_ilk)) = (&self.thread_state_store, ctx.src_ilk.as_deref())
        else {
            return Ok(None);
        };
        let record = store.get(src_ilk).await?;
        let Some(record) = record else {
            return Ok(None);
        };
        let state = serde_json::from_value::<FrontdeskThreadState>(record.data).map_err(|err| {
            fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                "invalid_frontdesk_thread_state: {err}"
            ))
        })?;
        Ok(Some(state))
    }

    async fn store_frontdesk_thread_state(
        &self,
        ctx: &BehaviorContext,
        state: &FrontdeskThreadState,
    ) -> fluxbee_ai_sdk::Result<()> {
        let (Some(store), Some(src_ilk)) = (&self.thread_state_store, ctx.src_ilk.as_deref())
        else {
            return Ok(());
        };
        let payload = serde_json::to_value(state).map_err(|err| {
            fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                "serialize_frontdesk_thread_state_failed: {err}"
            ))
        })?;
        store.put(src_ilk, payload, None).await
    }

    async fn delete_frontdesk_thread_state(
        &self,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<()> {
        let (Some(store), Some(src_ilk)) = (&self.thread_state_store, ctx.src_ilk.as_deref())
        else {
            return Ok(());
        };
        store.delete(src_ilk).await
    }

    /// The case's tenant pays for a registration's calls (docs/router-stream-v1.md §7.3); the root
    /// tenant, as `fallback_root`, while the case has none yet.
    fn usage_account(&self, ctx: &BehaviorContext) -> AiAccount {
        let case_tenant = case_tenant_of(&self.ilk_tenant, ctx.src_ilk.as_deref(), None).ok();
        AiAccount::charge(
            self.usage.clone(),
            &self.node_name,
            case_tenant,
            TenantSource::Case,
        )
        .with_node_ilk(self.self_ilk_id.clone())
        .with_counterpart(ctx.src_ilk.clone())
        .with_trace(ctx.trace_id.clone())
        .with_thread(ctx.thread_id.clone())
    }

    async fn handle_frontdesk_handoff(
        &self,
        msg: &Message,
        ctx: &BehaviorContext,
        handoff: FrontdeskHandoffPayload,
    ) -> fluxbee_ai_sdk::Result<Message> {
        let mut result = frontdesk_result_payload(
            "error",
            "INVALID_REQUEST",
            "I could not process the registration handoff.",
        );
        result.error_code = Some("invalid_request".to_string());
        result.error_detail = Some("Unsupported handoff payload".to_string());
        result.ilk_id = ctx.src_ilk.clone();

        if !frontdesk_handoff_sender_allowed(msg.routing.src_l2_name.as_deref()) {
            result.error_detail =
                Some("a frontdesk_handoff is accepted only from an IO node".to_string());
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                src_l2_name = ?msg.routing.src_l2_name,
                "frontdesk handoff refused: the sender is not an IO node (not registered)"
            );
            return build_frontdesk_result_reply(msg, result);
        }
        if handoff.operation != "complete_registration" {
            result.human_message = "The requested operation is not supported.".to_string();
            result.error_detail = Some(format!(
                "Unsupported frontdesk handoff operation: {}",
                handoff.operation
            ));
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                operation = %handoff.operation,
                "frontdesk handoff: unsupported operation (not registered)"
            );
            return build_frontdesk_result_reply(msg, result);
        }

        let previous_state = self.load_frontdesk_thread_state(ctx).await?;
        let mut name = handoff
            .subject
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                previous_state
                    .as_ref()
                    .and_then(|state| state.collected.name.clone())
            });
        let handoff_email = handoff
            .subject
            .email
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);
        let phone = handoff
            .subject
            .phone
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                previous_state
                    .as_ref()
                    .and_then(|state| state.collected.phone.clone())
            });
        let company_name = handoff
            .subject
            .company_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                previous_state
                    .as_ref()
                    .and_then(|state| state.collected.company_name.clone())
            });
        // The tenant of the case is the one SY.identity holds for its ILK; the handoff's tenant_id
        // only has to agree with it. Without one, or when it is the root tenant (where nobody
        // registers), nothing is registered and no tenant is created. An identity SHM that cannot
        // be read, after reading it again, answers IDENTITY_UNAVAILABLE: the handoff sent again
        // may pass (FINDINGS A-303). Read here once: the registration below takes this tenant.
        let informed_tenant_id = handoff
            .tenant_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);
        let tenant_id = match case_tenant_to_register(
            &self.ilk_tenant,
            self.shm_read_retry,
            ctx.src_ilk.as_deref(),
            informed_tenant_id.as_deref(),
        )
        .await
        {
            Ok(tenant_id) => tenant_id,
            Err(error_code) => {
                // Without src_ilk there is no case at all: that is an invalid request.
                let error = if ctx.src_ilk.is_some() {
                    case_tenant_error_payload(error_code)
                } else {
                    missing_src_ilk_payload()
                };
                if error_code == CASE_TENANT_UNREADABLE {
                    tracing::warn!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        src_ilk = ?ctx.src_ilk,
                        error_code,
                        "frontdesk handoff: the tenant of the case could not be read for now (ilk NOT registered); sending the handoff again may pass"
                    );
                } else {
                    tracing::warn!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        src_ilk = ?ctx.src_ilk,
                        informed_tenant_id = ?informed_tenant_id,
                        error_code = error["error_code"].as_str().unwrap_or_default(),
                        "frontdesk handoff: no tenant to register the case into (ilk NOT registered, no tenant created)"
                    );
                }
                let result =
                    build_frontdesk_result_from_register_response(&error, ctx.src_ilk.clone());
                return build_frontdesk_result_reply(msg, result);
            }
        };

        // The handoff's email is vouched: the IO node that sent it answers for it. The case keeps
        // it where only this code writes until it registers, so a later turn (a handoff without
        // an email, or a registration's answer) still registers it as vouched.
        let vouched_email = match handoff_email {
            Some(email) => {
                self.store_vouched_email(ctx, &email).await?;
                Some(email)
            }
            None => self.load_vouched_email(ctx).await?,
        };
        let mut email = vouched_email.clone().or_else(|| {
            previous_state
                .as_ref()
                .and_then(|state| state.collected.email.clone())
        });

        // Merge free-form attributes across turns, symmetric with company_name: current handoff
        // wins, else recover from the partial state collected on an earlier (incomplete) turn.
        let attributes = handoff.subject.attributes.clone().or_else(|| {
            previous_state
                .as_ref()
                .and_then(|state| state.collected.attributes.clone())
        });

        let missing_fields = frontdesk_missing_fields(name.as_deref(), email.as_deref());
        if !missing_fields.is_empty() {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                tenant_id = %tenant_id,
                missing = ?missing_fields,
                has_name = name.is_some(),
                has_email = email.is_some(),
                "frontdesk handoff incomplete → needs_input (ilk NOT registered)"
            );
            let state = FrontdeskThreadState {
                status: Some("collecting".to_string()),
                collected: FrontdeskCollectedState {
                    name: name.take(),
                    email: email.take(),
                    phone,
                    company_name,
                    attributes,
                },
                tenant_id: Some(tenant_id.clone()),
                registration_status: previous_state
                    .as_ref()
                    .and_then(|state| state.registration_status.clone())
                    .or(Some("temporary".to_string())),
                register_attempted: false,
                register_error: None,
            };
            self.store_frontdesk_thread_state(ctx, &state).await?;
            let mut payload = frontdesk_result_payload(
                "needs_input",
                "MISSING_REQUIRED_FIELDS",
                frontdesk_missing_fields_message(&missing_fields),
            );
            payload.missing_fields = missing_fields;
            payload.ilk_id = ctx.src_ilk.clone();
            payload.tenant_id = Some(tenant_id);
            payload.registration_status = Some("temporary".to_string());
            return build_frontdesk_result_reply(msg, payload);
        }

        let tool = IlkRegisterTool {
            scoped_src_ilk: ctx.src_ilk.clone(),
            case_tenant: Some(tenant_id.clone()),
            vouched_email,
            thread_state_store: self.thread_state_store.clone(),
            ilk_tenant: self.ilk_tenant.clone(),
            shm_retry: self.shm_read_retry,
            identity: self.gov_identity.clone(),
            bridge: self.gov_identity_bridge.clone(),
            retry: self.register_retry,
            turn_answer: None,
        };
        let registered_name = name
            .clone()
            .expect("validated handoff name should be present");
        let registered_email = email
            .clone()
            .expect("validated handoff email should be present");
        let register_arguments = json!({
            "identity_candidate": {
                "name": registered_name,
                "email": registered_email,
                "phone": phone,
                "company_name": company_name,
                "attributes": attributes
            }
        });
        let register_payload = tool.call(register_arguments).await?;
        let mut result =
            build_frontdesk_result_from_register_response(&register_payload, ctx.src_ilk.clone());
        if result.status == "ok" {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                result_code = %result.result_code,
                src_ilk = ?ctx.src_ilk,
                ilk_id = ?result.ilk_id,
                tenant_id = ?result.tenant_id,
                registration_status = ?result.registration_status,
                "frontdesk handoff REGISTERED (ILK_REGISTER complete)"
            );
            self.delete_frontdesk_thread_state(ctx).await?;
            if let Some(person) = ctx.src_ilk.as_deref() {
                self.registered_by_a_handoff(person).await;
            }
        } else {
            result.tenant_id.get_or_insert_with(|| tenant_id.clone());
            // A failure that may pass, which the tool already retried, leaves the case open: the
            // handoff sent again retries it (FINDINGS A-216). Any other failure closes it.
            let failed_for_now = result
                .error_code
                .as_deref()
                .is_some_and(identity_error_is_transient);
            let case_status = if failed_for_now {
                "awaiting_confirmation"
            } else {
                "completed_error"
            };
            // error_detail is not logged: it carries SY.identity's message, which can echo the
            // submitted identification.
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                result_code = %result.result_code,
                error_code = ?result.error_code,
                tenant_id = ?result.tenant_id,
                case_status,
                "frontdesk handoff register FAILED (ilk stays temporary)"
            );
            let state = FrontdeskThreadState {
                status: Some(case_status.to_string()),
                collected: FrontdeskCollectedState {
                    name,
                    email,
                    phone,
                    company_name,
                    attributes,
                },
                // The case keeps its tenant, so a retried handoff still reports it.
                tenant_id: Some(tenant_id),
                registration_status: result.registration_status.clone(),
                register_attempted: !failed_for_now,
                register_error: Some(FrontdeskRegisterErrorState {
                    error_code: result.error_code.clone(),
                    message: result
                        .error_detail
                        .clone()
                        .or(Some(result.human_message.clone())),
                }),
            };
            self.store_frontdesk_thread_state(ctx, &state).await?;
        }
        build_frontdesk_result_reply(msg, result)
    }

    /// The identity SHM's ILKs, read again after each of `shm_read_retry`'s waits while they
    /// cannot be read (FINDINGS A-303).
    async fn read_ilks(&self) -> Result<Vec<fluxbee_sdk::IdentityIlkOption>, String> {
        let mut reads = 0usize;
        loop {
            let reason = match (self.ilks)() {
                Ok(ilks) => return Ok(ilks),
                Err(reason) => reason,
            };
            let Some(wait) = self.shm_read_retry.backoff.get(reads).copied() else {
                return Err(reason);
            };
            reads += 1;
            tokio::time::sleep(wait).await;
        }
    }

    /// Asks SY.identity `action` for `person`: `ILK_BEGIN_REGISTRATION` or
    /// `ILK_CANCEL_REGISTRATION`, the frontdesk's alone.
    async fn identity_call(
        &self,
        action: &str,
        person: &str,
    ) -> std::result::Result<(), IdentityError> {
        let Some(bridge) = &self.gov_identity_bridge else {
            return Err(identity_bridge_missing());
        };
        bridge
            .call_ok(&self.gov_identity, action, json!({ "ilk_id": person }))
            .await
            .map(|_| ())
    }

    /// The registration the frontdesk holds for `person`, if it holds one. A record that does not
    /// read as one is deleted and taken as none: stored data is never migrated.
    async fn load_registration(
        &self,
        person: &str,
    ) -> fluxbee_ai_sdk::Result<Option<Registration>> {
        let Some(store) = &self.thread_state_store else {
            return Ok(None);
        };
        let key = registration_key(person);
        let Some(record) = store.get(&key).await? else {
            return Ok(None);
        };
        match serde_json::from_value(record.data) {
            Ok(registration) => Ok(Some(registration)),
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    person = %person,
                    error = %err,
                    "frontdesk: a kept registration does not read as one: deleted"
                );
                store.delete(&key).await?;
                Ok(None)
            }
        }
    }

    async fn store_registration(
        &self,
        person: &str,
        registration: &Registration,
    ) -> fluxbee_ai_sdk::Result<()> {
        let Some(store) = &self.thread_state_store else {
            return Err(AiSdkError::Protocol(
                "the frontdesk has no state store: it keeps no registration".to_string(),
            ));
        };
        store
            .put(
                &registration_key(person),
                serde_json::to_value(registration)?,
                None,
            )
            .await
    }

    async fn close_registration(&self, person: &str) {
        let Some(store) = &self.thread_state_store else {
            return;
        };
        if let Err(err) = store.delete(&registration_key(person)).await {
            tracing::warn!(
                node_name = %self.node_name,
                person = %person,
                error = %err,
                "frontdesk: a registration that ended stays kept"
            );
        }
    }

    /// A door's `registration_request` (docs/registration-by-capability-v1.md §6): it refused a
    /// request because its person is not registered. It is taken only from a capability of the ED
    /// it names, as identity says. A person the frontdesk is already registering gets one more
    /// asker and no new question (detail 5). Otherwise the model writes the question, identity
    /// takes the person to `registering`, the registration is kept, and the question goes into the
    /// person's conversation; when any of that fails nobody was asked, and the ED is told so
    /// (detail 3). The door gets no answer: it already refused its request.
    async fn take_registration_request(&self, msg: &Message) {
        let request = match registration_request_of(msg) {
            Ok(request) => request,
            Err(why) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    why = %why,
                    "frontdesk: a registration_request refused: nobody is asked, nobody is told"
                );
                return;
            }
        };
        let person = request.person().trim().to_string();
        let ilks = match self.read_ilks().await {
            Ok(ilks) => ilks,
            Err(reason) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    capability = %request.capability,
                    reason = %reason,
                    "frontdesk: a registration_request dropped: the identity SHM cannot be read, so whether its sender is a capability of its ED is unknown"
                );
                return;
            }
        };
        let ed = ilks
            .iter()
            .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(request.ed_ilk.trim()));
        let asked_by_a_door =
            capabilities_of(&ilks, &request.ed_ilk, ed.map(|ed| ed.tenant_id.as_str()))
                .iter()
                .any(|door| door.node_name == request.capability);
        if !asked_by_a_door {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                capability = %request.capability,
                ed_ilk = %request.ed_ilk,
                "frontdesk: a registration_request refused: identity names its sender no capability of that ED"
            );
            return;
        }

        let _gate = self.person_gates.hold(&person).await;
        match self.load_registration(&person).await {
            Ok(Some(mut registration)) => {
                if registration
                    .askers
                    .iter()
                    .any(|asker| asker.same_asker(&request))
                {
                    tracing::info!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        person = %person,
                        ed_ilk = %request.ed_ilk,
                        "frontdesk: asked again from the same conversation: nothing changes"
                    );
                    return;
                }
                registration.askers.push(request.clone());
                match self.store_registration(&person, &registration).await {
                    Ok(()) => tracing::info!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        person = %person,
                        ed_ilk = %request.ed_ilk,
                        askers = registration.askers.len(),
                        "frontdesk: one more ED waits for the registration's end (the person is asked nothing more)"
                    ),
                    Err(err) => {
                        tracing::warn!(
                            node_name = %self.node_name,
                            trace_id = %msg.routing.trace_id,
                            person = %person,
                            error = %err,
                            "frontdesk: one more asker could not be kept: it is told now"
                        );
                        self.tell_asker(
                            &request,
                            Some(NotRegistered::Failed),
                            &registration.conversation,
                            None,
                        )
                        .await;
                    }
                }
                return;
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    error = %err,
                    "frontdesk: its registrations cannot be read: nobody is asked"
                );
                self.tell_asker(
                    &request,
                    Some(NotRegistered::NeverAsked),
                    &request.conversation,
                    None,
                )
                .await;
                return;
            }
        }

        // The door's copy of identity was behind: the person is registered already.
        let registered = ilks
            .iter()
            .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(&person))
            .is_some_and(|ilk| {
                ilk.registration_status != REGISTRATION_STATUS_TEMPORARY
                    && ilk.registration_status != REGISTRATION_STATUS_REGISTERING
            });
        if registered {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                person = %person,
                ed_ilk = %request.ed_ilk,
                "frontdesk: the person is registered already: its ED is told so"
            );
            self.tell_asker(&request, None, &request.conversation, None)
                .await;
            return;
        }

        let ctx = BehaviorContext {
            thread_id: Some(request.conversation.thread_id.clone()),
            src_ilk: Some(person.clone()),
            trace_id: Some(msg.routing.trace_id.clone()),
            register_answer: RegisterAnswerSlot::default(),
        };
        let language = ed.and_then(|ed| (self.ed_language)(ed));
        let question = match self
            .write_question(&request, language.as_deref(), &ctx)
            .await
        {
            Ok(question) => question,
            Err(err) => {
                let provider = provider_error_of(&err);
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    provider_status = ?provider.map(|provider| provider.status),
                    provider_request_id = ?provider.and_then(|provider| provider.request_id.as_deref()),
                    error = %err,
                    "frontdesk: the question could not be written: nobody is asked"
                );
                self.tell_asker(
                    &request,
                    Some(NotRegistered::NeverAsked),
                    &request.conversation,
                    None,
                )
                .await;
                return;
            }
        };
        if let Err(err) = self
            .identity_call(MSG_ILK_BEGIN_REGISTRATION, &person)
            .await
        {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                person = %person,
                error = %identity_error_log_summary(&err),
                "frontdesk: identity did not take the person to registering: nobody is asked"
            );
            self.tell_asker(
                &request,
                Some(NotRegistered::NeverAsked),
                &request.conversation,
                None,
            )
            .await;
            return;
        }
        let registration = Registration {
            conversation: request.conversation.clone(),
            question,
            askers: vec![request.clone()],
        };
        let sent = match self.store_registration(&person, &registration).await {
            Ok(()) => match build_text_response(registration.question.clone()) {
                Ok(payload) => self.outbox.ask(&registration.conversation, payload).await,
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        };
        match sent {
            Ok(question_trace) => tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                question_trace = %question_trace,
                person = %person,
                ed_ilk = %request.ed_ilk,
                capability = %request.capability,
                action = %request.action,
                io_node = %request.conversation.io_node,
                channel = ?request.conversation.channel,
                language = ?language,
                "frontdesk: a registration started: the person is asked their name"
            ),
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    error = %err,
                    "frontdesk: the registration could not be kept or its question sent: it ends as never asked"
                );
                self.end_not_registered(&person, &registration, NotRegistered::NeverAsked, None)
                    .await;
            }
        }
    }

    /// The question a registration asks, written by the model for `request`'s person: in the
    /// default language of the ED that asked, with the name the channel shows when it shows one
    /// (docs/registration-by-capability-v1.md §6, detail 8).
    async fn write_question(
        &self,
        request: &RegistrationRequest,
        language: Option<&str>,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<String> {
        let input = format!(
            "Channel: {}\nName the channel shows: {}\nLanguage: {}",
            request
                .conversation
                .channel
                .as_deref()
                .unwrap_or("not known"),
            request
                .conversation
                .sender_name
                .as_deref()
                .unwrap_or("none"),
            language.unwrap_or("not known: write in English"),
        );
        let behavior = self.behavior.read().await.clone();
        let question = match behavior {
            None => {
                return Err(AiSdkError::Protocol(
                    "the frontdesk has no AI behavior: it writes no question".to_string(),
                ))
            }
            Some(NodeBehavior::Echo) => format!("Echo: {input}"),
            Some(NodeBehavior::OpenAiChat(openai)) => {
                self.run_ai_chat(
                    &openai,
                    QUESTION_TURN,
                    input,
                    None,
                    ctx,
                    FunctionToolRegistry::new(),
                )
                .await?
            }
        };
        let question = question.trim();
        if question.is_empty() {
            return Err(AiSdkError::Protocol(
                "the model wrote no question".to_string(),
            ));
        }
        Ok(question.to_string())
    }

    /// A person's message (docs/registration-by-capability-v1.md §6). In the conversation of the
    /// registration the frontdesk holds for them it is their answer, and ends it one way or the
    /// other. In any other conversation it ends the registration as not registered, and is given
    /// back so it reaches the node it named (detail 2). With no registration here, the router
    /// brought it for one that is over, or that the frontdesk lost: identity is asked to cancel
    /// it, and the message is given back. A message nobody brought as a registering person's is
    /// refused for good: the frontdesk registers whom a capability asks it to.
    async fn take_person_message(&self, msg: &Message) -> Option<Message> {
        let ctx = BehaviorContext::of(msg);
        let brought = brought_as_registering(msg);
        // No text and no sender id: what a frontdesk receives is the person's own identity data.
        tracing::info!(
            node_name = %self.node_name,
            trace_id = %msg.routing.trace_id,
            src_ilk = ?ctx.src_ilk,
            sender_kind = ?incoming_sender_kind(msg),
            thread_id = ?ctx.thread_id,
            brought_as_registering = brought,
            "incoming user message"
        );
        let Some(person) = ctx.src_ilk.clone() else {
            return not_taken(msg, false, "the message names no person");
        };
        let _gate = self.person_gates.hold(&person).await;
        let registration = match self.load_registration(&person).await {
            Ok(registration) => registration,
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    error = %err,
                    "frontdesk: its registrations cannot be read: the message is given back for the moment"
                );
                return not_taken(msg, true, "the frontdesk cannot read its registrations now");
            }
        };
        let Some(registration) = registration else {
            if !brought {
                tracing::info!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    "frontdesk: a message of a person nobody asked it to register (refused)"
                );
                return not_taken(
                    msg,
                    false,
                    "the frontdesk registers a person a capability asks it to: nobody asked for this one",
                );
            }
            match self
                .identity_call(MSG_ILK_CANCEL_REGISTRATION, &person)
                .await
            {
                Ok(()) => tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    "frontdesk: a person was registering with no registration here: cancelled, and the message given back"
                ),
                Err(err) => tracing::info!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    person = %person,
                    identity = %identity_error_log_summary(&err),
                    "frontdesk: a message brought for a registration that is over: given back"
                ),
            }
            return not_taken(
                msg,
                true,
                "the registration is over: the message goes to the node it named",
            );
        };
        let here = CapabilityConversation::of_turn(msg)
            .is_some_and(|turn| same_conversation(&turn, &registration.conversation));
        if !here {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                person = %person,
                "frontdesk: the person wrote in another conversation: the registration ends, and the message is given back"
            );
            self.end_not_registered(&person, &registration, NotRegistered::WroteElsewhere, None)
                .await;
            return not_taken(
                msg,
                true,
                "the registration ended: the message goes to the node it named",
            );
        }
        match self.read_answer(&registration, msg, &ctx).await {
            AnswerRead::Registered => self.end_registered(&person, &registration).await,
            AnswerRead::NotGiven => {
                self.end_not_registered(&person, &registration, NotRegistered::NotGiven, Some(msg))
                    .await
            }
            AnswerRead::Failed => {
                self.end_not_registered(&person, &registration, NotRegistered::Failed, Some(msg))
                    .await
            }
        }
        None
    }

    /// Reads the person's answer to `registration`'s question with the model, which registers them
    /// with `ilk_register` when they gave their name. What happened is the tool's to say, never
    /// the model's text: registered when its registration answered ok, failed when it answered an
    /// error or the model failed before any, and not given when the model called no tool.
    async fn read_answer(
        &self,
        registration: &Registration,
        msg: &Message,
        ctx: &BehaviorContext,
    ) -> AnswerRead {
        let behavior = self.behavior.read().await.clone();
        let openai = match behavior {
            Some(NodeBehavior::OpenAiChat(openai)) => openai,
            // An echo reads nothing: nobody gave a name.
            Some(NodeBehavior::Echo) => return AnswerRead::NotGiven,
            None => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    "frontdesk: no AI behavior to read the person's answer with"
                );
                return AnswerRead::Failed;
            }
        };
        let options = ModelInputOptions {
            multimodal: openai.multimodal,
            ..ModelInputOptions::default()
        };
        let input =
            match resolve_model_input_from_payload_with_options(&msg.payload, &options).await {
                Ok(input) => input,
                Err(err) => {
                    tracing::warn!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        error = %err,
                        "frontdesk: the person's answer could not be read"
                    );
                    return AnswerRead::Failed;
                }
            };
        let input_parts = openai
            .multimodal
            .then(|| build_model_user_content_parts(&input));
        let mut tools = FunctionToolRegistry::new();
        if let Err(err) = tools.register(Arc::new(self.register_tool(ctx))) {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                error = %err,
                "frontdesk: ilk_register could not be given to the model"
            );
            return AnswerRead::Failed;
        }
        let turn = format!(
            "{ANSWER_TURN}\nThe question you asked: {}",
            json!(registration.question)
        );
        let ran = self
            .run_ai_chat(
                &openai,
                &turn,
                input.prompt_text.clone(),
                input_parts,
                ctx,
                tools,
            )
            .await;
        match (ctx.registration(), ran) {
            (Some(answer), _) if answer.get("status").and_then(Value::as_str) == Some("ok") => {
                AnswerRead::Registered
            }
            (Some(answer), _) => {
                // Read outside the macro: inside it `Value` names tracing's trait.
                let error_code = answer.get("error_code").and_then(Value::as_str);
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    error_code = ?error_code,
                    "frontdesk: the person gave their name and the registration failed"
                );
                AnswerRead::Failed
            }
            (None, Ok(_)) => AnswerRead::NotGiven,
            (None, Err(err)) => {
                let provider = provider_error_of(&err);
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    model = %openai.model,
                    provider_status = ?provider.map(|provider| provider.status),
                    provider_request_id = ?provider.and_then(|provider| provider.request_id.as_deref()),
                    error = %err,
                    "frontdesk: the model could not read the person's answer"
                );
                AnswerRead::Failed
            }
        }
    }

    /// The person is registered: the registration closes, and every ED that asked is told. The
    /// frontdesk says nothing more to the person: the next word is their ED's
    /// (docs/registration-by-capability-v1.md §5).
    async fn end_registered(&self, person: &str, registration: &Registration) {
        tracing::info!(
            node_name = %self.node_name,
            person = %person,
            askers = registration.askers.len(),
            "frontdesk: a registration ended: registered"
        );
        self.close_registration(person).await;
        for asker in &registration.askers {
            self.tell_asker(asker, None, &registration.conversation, None)
                .await;
        }
    }

    /// Nobody was registered, for `reason`: in this order, identity takes the person back to
    /// `temporary`, the registration closes, and every ED that asked is told
    /// (docs/registration-by-capability-v1.md §6, detail 3). A step that fails never stops the
    /// next. `last` is the person's message that ended it, which nobody answered.
    async fn end_not_registered(
        &self,
        person: &str,
        registration: &Registration,
        reason: NotRegistered,
        last: Option<&Message>,
    ) {
        tracing::info!(
            node_name = %self.node_name,
            person = %person,
            reason = ?reason,
            askers = registration.askers.len(),
            "frontdesk: a registration ended: not registered"
        );
        if let Err(err) = self
            .identity_call(MSG_ILK_CANCEL_REGISTRATION, person)
            .await
        {
            tracing::warn!(
                node_name = %self.node_name,
                person = %person,
                error = %identity_error_log_summary(&err),
                "frontdesk: identity did not take the person back to temporary (their next message cancels it)"
            );
        }
        self.close_registration(person).await;
        for asker in &registration.askers {
            self.tell_asker(asker, Some(reason), &registration.conversation, last)
                .await;
        }
    }

    /// Tells the ED of `asker` how the registration ended: `reason` is None for a person
    /// registered. `asked_in` is the conversation the person was asked in. The ED of that
    /// conversation gets `last`, the person's message nobody answered, as the result's payload,
    /// when the registration ended on it; every other result carries a line that says it.
    async fn tell_asker(
        &self,
        asker: &RegistrationRequest,
        reason: Option<NotRegistered>,
        asked_in: &CapabilityConversation,
        last: Option<&Message>,
    ) {
        let mut result = RegistrationResult::of(asker, reason, asked_in);
        let unanswered = last.filter(|_| {
            result.asked_here
                && matches!(
                    reason,
                    Some(NotRegistered::NotGiven | NotRegistered::Failed)
                )
        });
        result.carries_message = unanswered.is_some();
        let payload = match unanswered {
            Some(msg) => Ok(msg.payload.clone()),
            None => build_text_response(result.line()),
        };
        let sent = match payload {
            Ok(payload) => self.outbox.tell(&asker.ed_node, &result, payload).await,
            Err(err) => Err(err),
        };
        match sent {
            Ok(result_trace) => tracing::info!(
                node_name = %self.node_name,
                result_trace = %result_trace,
                ed_node = %asker.ed_node,
                ed_ilk = %asker.ed_ilk,
                request_id = %asker.request_id,
                status = %result.status,
                reason = ?result.reason,
                asked_here = result.asked_here,
                carries_message = result.carries_message,
                "frontdesk: an ED was told its registration's result"
            ),
            Err(err) => tracing::warn!(
                node_name = %self.node_name,
                ed_node = %asker.ed_node,
                ed_ilk = %asker.ed_ilk,
                request_id = %asker.request_id,
                status = %result.status,
                error = %err,
                "frontdesk: an ED could not be told its registration's result"
            ),
        }
    }

    /// A handoff registered a person the frontdesk was asking their name: that registration ends
    /// registered too, and its EDs are told.
    async fn registered_by_a_handoff(&self, person: &str) {
        let _gate = self.person_gates.hold(person).await;
        if let Ok(Some(registration)) = self.load_registration(person).await {
            self.end_registered(person, &registration).await;
        }
    }

    /// A turn's key.
    async fn resolve_ai_api_key(&self, provider: AiProvider) -> Option<String> {
        self.resolve_ai_api_key_with_source(provider, VaultWait::UntilReachable)
            .await
            .0
    }

    async fn configured_ai_provider(&self) -> AiProvider {
        self.behavior
            .read()
            .await
            .as_ref()
            .and_then(|behavior| match behavior {
                NodeBehavior::OpenAiChat(ai) => Some(ai.provider),
                NodeBehavior::Echo => None,
            })
            .unwrap_or(AiProvider::OpenAi)
    }

    /// Model D' — same contract as ai-generic: resolve via
    /// `resolve_resource(Openai)`. SY.frontdesk.gov is a system node so its
    /// tenant is `DEFAULT_ROOT_TENANT_ID` (it doesn't get
    /// FLUXBEE_NODE_TENANT_ID like AI.* / IO.* dynamic spawns). While the vault gives no verdict the
    /// last key it gave goes on; with none yet, the lookup waits for it as `wait` says.
    async fn resolve_ai_api_key_with_source(
        &self,
        provider: AiProvider,
        wait: VaultWait,
    ) -> (Option<String>, OpenAiApiKeySource) {
        let Some(vault) = self.vault.as_ref() else {
            tracing::warn!(
                node_name = %self.node_name,
                "vault client unavailable (missing self_ilk_id / hive suffix); lookup skipped"
            );
            return (None, OpenAiApiKeySource::Missing);
        };
        let result = vault
            .resolve_resource_or_last(
                provider.resource_type(),
                fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
                Duration::from_secs(5),
                wait.for_the_first_key(),
                &self.node_name,
            )
            .await;
        match result {
            Ok(Some(value)) => {
                let api_key = extract_openai_api_key_from_value(&value);
                if api_key.is_some() {
                    (api_key, OpenAiApiKeySource::Vault)
                } else {
                    tracing::warn!(
                        node_name = %self.node_name,
                        provider = %provider,
                        "vault AI secret did not carry a usable api_key"
                    );
                    (None, OpenAiApiKeySource::Missing)
                }
            }
            Ok(None) => (None, OpenAiApiKeySource::Missing),
            Err(err) => {
                tracing::warn!(error = %err, "frontdesk-gov vault resource lookup failed");
                (None, OpenAiApiKeySource::Missing)
            }
        }
    }

    /// Autonomous boot self-configure (SY.* pattern, cf. build_architect_ai_runtime): resolve the AI
    /// token from SY.vault (Model D', root tenant) and flip to Configured when it is present — the
    /// baked ai_chat behavior is already live, only the token decides the LLM gate. No token => stay
    /// Unconfigured (degraded: the deterministic JSON handoff still works; the LLM path enables when a
    /// VAULT_SECRET_CHANGED carries the token).
    /// Re-resolve the AI token from SY.vault (Model D', root tenant) and set the LLM gate live —
    /// Configured when the token resolves, Unconfigured when it does not; returns whether it resolved.
    /// A no-behavior FAILED_CONFIG node (broken hive.yaml) is left untouched — a token cannot help it.
    /// This is the frontdesk analog of `refresh_architect_ai_runtime`: the ONE resolve+set-state seam
    /// used at boot (waiting for the vault, FINDINGS A-141), on VAULT_SECRET_CHANGED, and on the
    /// CONFIG_SET refresh knob.
    async fn refresh_ai_gate(&self, wait: VaultWait) -> bool {
        if self.behavior.read().await.is_none() {
            return false;
        }
        let provider = self.configured_ai_provider().await;
        let resolved = self
            .resolve_ai_api_key_with_source(provider, wait)
            .await
            .0
            .is_some();
        let mut state = self.control_plane.write().await;
        if resolved {
            state.current_state = NodeLifecycleState::Configured;
            state.last_error = None;
        } else {
            state.current_state = NodeLifecycleState::Unconfigured;
            state.last_error = Some(missing_secret_error(provider));
        }
        resolved
    }

    async fn boot_self_configure(&self) {
        // No baked behavior (FAILED_CONFIG — e.g. hive.yaml broken) → a token cannot enable the LLM
        // path; leave the state (the deterministic handoff still works).
        if self.behavior.read().await.is_none() {
            return;
        }
        let provider = self.configured_ai_provider().await;
        // On an upgrade the whole hive restarts at once and the vault may not answer yet: the read
        // waits for it (VAULT_BOOT_WAIT), or the LLM path would stay off until a vault notice.
        if self.refresh_ai_gate(VaultWait::UntilReachable).await {
            tracing::info!(
                node_name = %self.node_name,
                provider = %provider,
                "frontdesk-gov autonomous bootstrap: AI token resolved from vault → Configured (LLM conversational path enabled)"
            );
        } else {
            tracing::warn!(
                node_name = %self.node_name,
                provider = %provider,
                "frontdesk-gov autonomous bootstrap: no AI token in vault → degraded (Unconfigured); deterministic handoff works, LLM path enables on VAULT_SECRET_CHANGED"
            );
        }
    }

    async fn handle_vault_secret_changed(&self, msg: &Message) {
        let payload: VaultSecretChangedPayload = match serde_json::from_value(msg.payload.clone()) {
            Ok(payload) => payload,
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    error = %err,
                    "frontdesk-gov ignoring malformed VAULT_SECRET_CHANGED payload"
                );
                return;
            }
        };
        let provider = self.configured_ai_provider().await;
        let resource_type = provider.to_string();
        let interest = VaultSecretInterest {
            resource_type: &resource_type,
            my_tenant: fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
            my_ilk: self.self_ilk_id.as_deref(),
            system_caller: true,
        };
        if !payload.matches_interest(&interest) {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                resource_type = %payload.resource_type,
                payload_tenant = %payload.tenant_id,
                payload_ilk = ?payload.ilk,
                my_tenant = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
                my_ilk = ?self.self_ilk_id,
                "frontdesk-gov VAULT_SECRET_CHANGED does not match interest; ignoring"
            );
            return;
        }

        // No baked behavior (FAILED_CONFIG) → a token change/delete cannot enable the LLM path; leave
        // the state (the deterministic handoff still works regardless).
        if self.behavior.read().await.is_none() {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                "frontdesk-gov AI vault secret changed but no baked behavior (FAILED_CONFIG); LLM path stays disabled"
            );
            return;
        }
        if matches!(payload.op, fluxbee_sdk::protocol::VaultSecretOp::Delete) {
            {
                let mut state = self.control_plane.write().await;
                state.current_state = NodeLifecycleState::Unconfigured;
                state.last_error = Some(missing_secret_error(provider));
            }
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                key = %payload.key,
                version = payload.version,
                "frontdesk-gov AI vault secret deleted → degraded (Unconfigured); deterministic handoff still works, LLM path re-enables when the secret is restored"
            );
            return;
        }

        // Autonomous refresh (cf. refresh_architect_ai_runtime): ACT on the broadcast — re-resolve the
        // token and flip the LLM gate live via the shared seam.
        if self.refresh_ai_gate(VaultWait::Once).await {
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                op = %payload.op.as_str(),
                key = %payload.key,
                version = payload.version,
                "frontdesk-gov AI vault secret changed → resolved → Configured (LLM conversational path live)"
            );
        } else {
            tracing::warn!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                op = %payload.op.as_str(),
                key = %payload.key,
                version = payload.version,
                "frontdesk-gov AI vault secret changed but no usable api_key → degraded (Unconfigured)"
            );
        }
    }

    /// A control verb runs only as the router's authority gate delivers it, from the node that
    /// sends it (`control_request`): SY.admin@motherbee for the config, this hive's orchestrator for
    /// the status. Anything else that names a verb is refused with `unauthorized`. A notice or a
    /// reply is never answered (`is_infrastructure_message`, FINDINGS A-112).
    async fn handle_control_plane(&self, msg: Message) -> fluxbee_ai_sdk::Result<Option<Message>> {
        if is_infrastructure_message(&msg) {
            note_infrastructure_message(&self.node_name, &msg);
            return Ok(None);
        }
        let Some(command) = msg.meta.msg.as_deref() else {
            return Ok(None);
        };
        let (response_msg, response_payload) =
            match control_request(&msg, &self.node_name, &CONTROL_VERBS) {
                ControlRequest::Run(MSG_NODE_STATUS_GET) => (
                    MSG_NODE_STATUS_GET_RESPONSE,
                    self.build_node_status_get_response().await,
                ),
                ControlRequest::Run(MSG_CONFIG_SET) => {
                    (MSG_CONFIG_RESPONSE, self.apply_config_set(&msg).await)
                }
                ControlRequest::Run(MSG_CONFIG_GET) => {
                    (MSG_CONFIG_RESPONSE, self.build_config_get_response().await)
                }
                ControlRequest::Run(MSG_PING) => ("PONG", self.build_ping_response().await),
                ControlRequest::Run(MSG_STATUS) => {
                    ("STATUS_RESPONSE", self.build_status_response().await)
                }
                ControlRequest::Refuse { verb, reason } => {
                    tracing::warn!(
                        node_name = %self.node_name,
                        trace_id = %msg.routing.trace_id,
                        src_l2_name = ?msg.routing.src_l2_name,
                        msg_type = %msg.meta.msg_type,
                        msg = %command,
                        reason = %reason,
                        "control request refused (unauthorized)"
                    );
                    self.refused_control_response(verb, reason).await
                }
                ControlRequest::Run(_) | ControlRequest::Other => {
                    let state = self.control_plane.read().await.current_state;
                    (
                        MSG_CONFIG_RESPONSE,
                        self.error_response(
                            "unknown_system_msg",
                            format!("Unsupported control-plane command: {command}"),
                            1,
                            0,
                            state.as_str(),
                        ),
                    )
                }
            };
        Ok(Some(build_control_plane_response(
            &msg,
            response_msg,
            response_payload,
        )))
    }

    /// The answer to a control request the node refuses: the response its verb names, so the
    /// sender does not wait out its timeout, with the error code `unauthorized` in that response's
    /// own shape.
    async fn refused_control_response(&self, verb: &str, reason: String) -> (&'static str, Value) {
        let response_msg = match verb {
            MSG_NODE_STATUS_GET => MSG_NODE_STATUS_GET_RESPONSE,
            MSG_PING => "PONG",
            MSG_STATUS => "STATUS_RESPONSE",
            _ => MSG_CONFIG_RESPONSE,
        };
        if response_msg != MSG_CONFIG_RESPONSE {
            let refusal =
                json!({"status": "error", "error_code": "unauthorized", "message": reason});
            return (response_msg, refusal);
        }
        let state = self.control_plane.read().await;
        let refusal = self.error_response(
            "unauthorized",
            reason,
            state.schema_version,
            state.config_version,
            state.current_state.as_str(),
        );
        (response_msg, refusal)
    }

    async fn apply_config_set(&self, msg: &Message) -> Value {
        let subsystem = match msg.payload.get("subsystem").and_then(Value::as_str) {
            Some(value) if value == "ai_node" => value,
            Some(value) => {
                return self.invalid_config_response(
                    None,
                    None,
                    format!("Invalid payload.subsystem: expected 'ai_node', got '{value}'"),
                );
            }
            None => {
                return self.invalid_config_response(
                    None,
                    None,
                    "Missing required field: payload.subsystem".to_string(),
                );
            }
        };

        let requested_node_name = match msg.payload.get("node_name").and_then(Value::as_str) {
            Some(value) => value,
            None => {
                return self.invalid_config_response(
                    None,
                    None,
                    "Missing required field: payload.node_name".to_string(),
                );
            }
        };
        if !self.node_name_matches(requested_node_name) {
            return self.invalid_config_response(
                None,
                None,
                format!(
                    "Invalid payload.node_name: expected '{}', got '{}'",
                    self.node_name, requested_node_name
                ),
            );
        }

        let schema_version = match msg.payload.get("schema_version").and_then(Value::as_u64) {
            Some(raw) => match u32::try_from(raw) {
                Ok(value) => value,
                Err(_) => {
                    return self.invalid_config_response(
                        None,
                        None,
                        "Invalid payload.schema_version: must fit u32".to_string(),
                    );
                }
            },
            None => {
                return self.invalid_config_response(
                    None,
                    None,
                    "Missing required field: payload.schema_version".to_string(),
                );
            }
        };

        let config_version = match msg.payload.get("config_version").and_then(Value::as_u64) {
            Some(value) => value,
            None => {
                return self.invalid_config_response(
                    Some(schema_version),
                    None,
                    "Missing required field: payload.config_version".to_string(),
                );
            }
        };
        let apply_mode = match msg.payload.get("apply_mode").and_then(Value::as_str) {
            Some(value) => value,
            None => {
                return self.invalid_config_response(
                    Some(schema_version),
                    Some(config_version),
                    "Missing required field: payload.apply_mode".to_string(),
                );
            }
        };
        if apply_mode != "replace" {
            return self.error_response(
                "unsupported_apply_mode",
                format!("Unsupported payload.apply_mode='{apply_mode}' (only 'replace' is supported in current phase)"),
                schema_version,
                config_version,
                self.control_plane.read().await.current_state.as_str(),
            );
        }

        let _ = subsystem;
        // Autonomous node (Model D', like SY.architect's CONFIG_SET): the AI runtime is baked and
        // driven by the SY.vault token — NOTHING on the CONFIG_SET surface is settable. Reject any
        // config/secret/behavior field, then treat CONFIG_SET as a manual VAULT-REFRESH trigger:
        // re-resolve the token via the shared seam and report the resulting state. Nothing is persisted.
        if let Some(field) = frontdesk_rejected_config_field(&msg.payload) {
            return self.error_response(
                "config_not_accepted",
                format!(
                    "{field} is not accepted: SY.frontdesk.gov is autonomous — AI provider/model are the installation's (its installation file, docs/hive-config-update-v1.md §4) and the credential lives in SY.vault (resource_type=openai); CONFIG_SET only re-resolves the vault token."
                ),
                schema_version,
                config_version,
                self.control_plane.read().await.current_state.as_str(),
            );
        }
        let resolved = self.refresh_ai_gate(VaultWait::Once).await;
        tracing::info!(
            node_name = %self.node_name,
            resolved,
            "frontdesk-gov CONFIG_SET: Model D' vault re-resolve (no config accepted, nothing persisted)"
        );
        self.build_config_get_response().await
    }

    fn invalid_config_response(
        &self,
        schema_version: Option<u32>,
        config_version: Option<u64>,
        message: String,
    ) -> Value {
        self.error_response(
            "invalid_config",
            message,
            schema_version.unwrap_or(1),
            config_version.unwrap_or(0),
            NodeLifecycleState::Unconfigured.as_str(),
        )
    }

    fn error_response(
        &self,
        code: &str,
        message: String,
        schema_version: u32,
        config_version: u64,
        state: &str,
    ) -> Value {
        json!({
            "subsystem": "ai_node",
            "node_name": self.node_name.as_str(),
            "ok": false,
            "state": state,
            "schema_version": schema_version,
            "config_version": config_version,
            "error": {
                "code": code,
                "message": message
            },
            "effective_config": Value::Null
        })
    }

    fn node_name_matches(&self, requested: &str) -> bool {
        if requested == self.node_name {
            return true;
        }
        let with_hive_prefix = format!("{}@", self.node_name);
        requested.starts_with(&with_hive_prefix)
    }

    async fn build_config_get_response(&self) -> Value {
        let (
            state_name,
            config_source,
            schema_version,
            config_version,
            effective_config,
            last_error,
        ) = {
            let state = self.control_plane.read().await;
            (
                state.current_state.as_str().to_string(),
                state.config_source,
                state.schema_version,
                state.config_version,
                state.effective_config.clone(),
                state.last_error.clone(),
            )
        };
        // `ok` reflects the LLM gate (token resolved), NOT config presence: effective_config is always
        // Some (baked), so the truthful diagnostic is whether the node is Configured (token live).
        let configured = state_name == NodeLifecycleState::Configured.as_str();
        let provider = self.configured_ai_provider().await;
        let api_key_source = self
            .resolve_ai_api_key_with_source(provider, VaultWait::Once)
            .await
            .1;
        // Baked engine (the installation's provider/model, read at the start) — reported for diagnostics, mirroring
        // architect's config.ai block.
        let (engine_provider, engine_model) = match self.behavior.read().await.as_ref() {
            Some(NodeBehavior::OpenAiChat(rt)) => (rt.provider.to_string(), rt.model.clone()),
            _ => (provider.to_string(), String::new()),
        };
        // The same reason NODE_STATUS_GET reports: missing_secret or invalid_ai_config.
        let error = if configured {
            Value::Null
        } else {
            json!(last_error)
        };
        json!({
            "subsystem": "ai_node",
            "node_name": self.node_name.as_str(),
            "ok": configured,
            "state": state_name,
            "config_source": config_source,
            "api_key_source": api_key_source.as_str(),
            "schema_version": schema_version,
            "config_version": config_version,
            "config": {
                "ai": { "default_provider": engine_provider, "model": engine_model }
            },
            "contract": {
                "node_family": "SY",
                "node_kind": "SY.frontdesk.gov",
                "supports": ["CONFIG_GET", "CONFIG_SET"],
                "required_fields": [],
                "optional_fields": [],
                "resources": [{
                    "resource_type": provider.to_string(),
                    "required": true,
                    "source": "SY.vault",
                    "tenant_id": fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
                    "configured": api_key_source == OpenAiApiKeySource::Vault
                }],
                "notes": [
                    "SY.frontdesk.gov is autonomous: its behavior is a baked ai_chat frontdesk (runtime-owned prompt) and is NOT settable via CONFIG_SET.",
                    "The AI provider/model are the installation's: its installation file, or hive.yaml while this hive holds none (a baked fallback applies when neither names one).",
                    "The AI credential is resolved from SY.vault (resource_type=openai) at boot and on VAULT_SECRET_CHANGED; CONFIG_SET only RE-RESOLVES it — no config accepted, nothing persisted.",
                    "Secret plaintext is never persisted in node-local config or returned by CONFIG_GET."
                ]
            },
            "effective_config": effective_config.as_ref().map(redact_secrets),
            "error": error,
        })
    }

    async fn build_ping_response(&self) -> Value {
        let state = self.control_plane.read().await;
        json!({
            "ok": true,
            "node_name": self.node_name.as_str(),
            "state": state.current_state.as_str(),
        })
    }

    async fn build_status_response(&self) -> Value {
        let state = self.control_plane.read().await;
        let behavior_kind = self
            .behavior
            .read()
            .await
            .as_ref()
            .map(NodeBehavior::kind)
            .unwrap_or("none");
        json!({
            "state": state.current_state.as_str(),
            "node_name": self.node_name.as_str(),
            "behavior_kind": behavior_kind,
            "config_source": state.config_source,
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "last_error": state.last_error
        })
    }

    /// The SDK's managed answer: HEALTHY when CONFIGURED; DEGRADED, never ERROR, when the
    /// conversation is off (no key, or a bad hive.yaml `ai` section), with the reason in
    /// `last_error`. The deterministic handoff works either way. Its AI runtime's load follows
    /// (`node_status_payload`).
    async fn build_node_status_get_response(&self) -> Value {
        let state = self.control_plane.read().await;
        node_status_payload(
            state.current_state,
            state.last_error.as_ref(),
            self.runtime_load.snapshot(),
        )
    }
}

#[async_trait]
impl FunctionTool for IlkRegisterTool {
    fn definition(&self) -> FunctionToolDefinition {
        FunctionToolDefinition {
            name: "ilk_register".to_string(),
            description: "Register the person of this conversation in SY.identity under the name they confirmed. The person's ILK and the organization (tenant) come with the case: never name an ILK, and never ask for an organization. The name is all it needs; an email, a phone or a company go with it only when the person gave them unasked. A failure that may pass is already retried for a few seconds."
                .to_string(),
            parameters_json_schema: json!({
                "type": "object",
                "properties": {
                    "identity_candidate": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string", "minLength": 1 },
                            "email": { "type": "string", "minLength": 3 },
                            "phone": { "type": "string" },
                            "company_name": { "type": "string" },
                            "attributes": { "type": "object" }
                        },
                        "required": ["name"],
                        "additionalProperties": false
                    }
                },
                "required": ["identity_candidate"],
                "additionalProperties": false
            }),
        }
    }

    async fn call(&self, arguments: Value) -> fluxbee_ai_sdk::Result<Value> {
        // At most one ILK_REGISTER per turn, whatever the model does (the runner calls the tools
        // one after another): a later call gets the answer of the turn's registration again, and
        // nothing is sent. A call that sent nothing for what the model gave (a candidate without
        // its name) leaves the turn its registration; one whose case has no tenant to register
        // into, or whose tenant could not be read for now (FINDINGS A-303), is the turn's
        // attempt, as an ILK_REGISTER that failed.
        if let Some(sent) = self.turn_registration() {
            tracing::warn!(
                op = "ilk_register",
                ilk_id = ?self.scoped_src_ilk,
                "ilk_register called again in the same turn: the turn's registration answers it, nothing is sent"
            );
            return Ok(sent);
        }
        self.register(arguments).await
    }
}

impl IlkRegisterTool {
    /// The tenant the case registers into: the one its handoff already read (`case_tenant`), or,
    /// in a registration's turn, the one read from the identity SHM here, read again while it
    /// cannot be read (`case_tenant_to_register`).
    async fn tenant_to_register(&self, src_ilk: &str) -> Result<String, &'static str> {
        match &self.case_tenant {
            Some(tenant_id) => Ok(tenant_id.clone()),
            None => {
                case_tenant_to_register(&self.ilk_tenant, self.shm_retry, Some(src_ilk), None).await
            }
        }
    }

    /// Registers the case's person: the tool's answer, to the model or to the handoff.
    async fn register(&self, arguments: Value) -> fluxbee_ai_sdk::Result<Value> {
        let args: IlkRegisterArgs = serde_json::from_value(arguments).map_err(|err| {
            fluxbee_ai_sdk::errors::AiSdkError::Protocol(format!(
                "ilk_register: invalid arguments: {err}"
            ))
        })?;

        // The case's own ILK, never one the model names: a message without one registers nobody.
        let Some(src_ilk) = self
            .scoped_src_ilk
            .as_deref()
            .map(str::trim)
            .filter(|ilk| !ilk.is_empty())
        else {
            tracing::warn!(
                op = "ilk_register",
                "the message carries no src_ilk: ILK_REGISTER not sent, whatever the model names"
            );
            return Ok(missing_src_ilk_payload());
        };

        if args.identity_candidate.name.trim().is_empty() {
            return Ok(json!({
                "status": "error",
                "error_code": "invalid_identity_candidate",
                "message": "identity_candidate.name is required",
                "retryable": false
            }));
        }

        // The tenant of the case, never one the person or the LLM gives, never a new one, and
        // never the root tenant: the one the handoff read, or read here.
        let tenant_id = match self.tenant_to_register(src_ilk).await {
            Ok(tenant_id) => tenant_id,
            Err(error_code) => {
                let answer = case_tenant_error_payload(error_code);
                if error_code == CASE_TENANT_UNREADABLE {
                    tracing::warn!(
                        op = "ilk_register",
                        src_ilk = %src_ilk,
                        error_code,
                        "the tenant of the case could not be read for now: ILK_REGISTER not sent; the same registration again may pass"
                    );
                } else {
                    tracing::warn!(
                        op = "ilk_register",
                        src_ilk = %src_ilk,
                        error_code,
                        "no tenant to register the case into: ILK_REGISTER not sent, no tenant created"
                    );
                }
                // The turn's attempt, as an ILK_REGISTER that failed: the turn answers it, and a
                // later call in the turn gets it again.
                self.keep_turn_answer(&answer);
                return Ok(answer);
            }
        };

        tracing::info!(
            op = "ilk_register",
            src_ilk = %src_ilk,
            tenant_id = %tenant_id,
            target = %self.identity.target,
            has_fallback = self.identity.fallback_target.is_some(),
            "dispatching identity registration request"
        );

        // The case's vouched email: the handoff's, else the one the case keeps.
        let vouched_email = match (&self.vouched_email, &self.thread_state_store) {
            (Some(email), _) => Some(email.clone()),
            (None, Some(store)) => read_vouched_email(store.as_ref(), src_ilk).await?,
            (None, None) => None,
        };
        let payload = json!({
            "ilk_id": src_ilk,
            "ilk_type": "human",
            "tenant_id": tenant_id,
            "identification": person_identification(
                args.identity_candidate,
                vouched_email.as_deref(),
            ),
        });
        // Only non-personal fields: the identification VALUES (name, email, phone, company,
        // attributes) never reach the logs, only which fields are present.
        tracing::info!(
            op = "ilk_register",
            target = %self.identity.target,
            msg = %MSG_ILK_REGISTER,
            ilk_id = %src_ilk,
            tenant_id = %tenant_id,
            identification_fields = ?present_identification_fields(&payload["identification"]),
            "sending ILK_REGISTER to identity"
        );
        let (result, attempts) = self.send_register(payload).await;

        let answer = match result {
            Ok(out) => {
                // The ilk the person ended on: this one, or after a merge by email the one that
                // already had that email.
                let ilk_id = out
                    .payload
                    .get("ilk_id")
                    .and_then(Value::as_str)
                    .unwrap_or(src_ilk)
                    .to_string();
                let merged = out
                    .payload
                    .get("merged")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                tracing::info!(
                    op = "ilk_register",
                    trace_id = %out.trace_id,
                    effective_target = %out.effective_target,
                    ilk_id = %ilk_id,
                    merged,
                    response_payload = %out.payload,
                    "received ILK_REGISTER response from identity"
                );
                // Registered: the case no longer keeps the email it was vouched with.
                if let (Some(_), Some(store)) = (&vouched_email, &self.thread_state_store) {
                    if let Err(err) = store.delete(&vouched_email_key(src_ilk)).await {
                        tracing::warn!(
                            op = "ilk_register",
                            ilk_id = %src_ilk,
                            error = %err,
                            "the case's vouched email stays after its registration"
                        );
                    }
                }
                json!({
                    "status": "ok",
                    "registered": true,
                    "merged": merged,
                    "ilk_id": ilk_id,
                    "tenant_id": tenant_id,
                    "effective_target": out.effective_target,
                    "trace_id": out.trace_id,
                    "identity_payload": out.payload
                })
            }
            Err(err) => {
                tracing::warn!(
                    op = "ilk_register",
                    target = %self.identity.target,
                    attempts,
                    error = %identity_error_log_summary(&err),
                    "ILK_REGISTER failed"
                );
                identity_error_to_tool_payload(&err)
            }
        };
        // The turn's registration: a later call in the turn gets this answer again (`call`).
        self.keep_turn_answer(&answer);
        Ok(answer)
    }

    /// Keeps `answer` as the turn's registration attempt (`turn_answer`), if the tool runs in a
    /// registration's turn.
    fn keep_turn_answer(&self, answer: &Value) {
        if let Some(Ok(mut slot)) = self.turn_answer.as_ref().map(|slot| slot.lock()) {
            *slot = Some(answer.clone());
        }
    }

    /// The answer of the registration this turn attempted, if it attempted one (`turn_answer`).
    fn turn_registration(&self) -> Option<Value> {
        self.turn_answer.as_ref()?.lock().ok()?.clone()
    }

    /// Sends the case's `ILK_REGISTER`, and sends it again while it fails for a reason that may
    /// pass and `retry` allows (FINDINGS A-216), all the attempts within `retry`'s one deadline.
    /// Registering again is safe: SY.identity replaces the identification of an ILK registered
    /// twice. Returns the last outcome and how many attempts it took.
    async fn send_register(
        &self,
        payload: Value,
    ) -> (
        std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError>,
        usize,
    ) {
        let started = tokio::time::Instant::now();
        let mut attempts = 0;
        loop {
            attempts += 1;
            // This attempt's timeout: what is left of the deadline, at most the identity's.
            let identity = GovIdentityConfig {
                timeout: self
                    .retry
                    .attempt_timeout(self.identity.timeout, started.elapsed()),
                ..self.identity.clone()
            };
            let result = match &self.bridge {
                Some(bridge) => {
                    bridge
                        .call_ok(&identity, MSG_ILK_REGISTER, payload.clone())
                        .await
                }
                None => Err(identity_bridge_missing()),
            };
            let err = match result {
                Ok(out) => return (Ok(out), attempts),
                Err(err) => err,
            };
            let wait = if identity_error_is_transient(&identity_error_code(&err)) {
                self.retry.wait_before_retry(attempts, started.elapsed())
            } else {
                None
            };
            let Some(wait) = wait else {
                return (Err(err), attempts);
            };
            tracing::warn!(
                op = "ilk_register",
                target = %self.identity.target,
                attempt = attempts,
                retry_in_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
                error = %identity_error_log_summary(&err),
                "ILK_REGISTER failed for a reason that may pass; sending it again"
            );
            tokio::time::sleep(wait).await;
        }
    }
}

/// The identification a person's `ILK_REGISTER` carries (docs/control-path-hardening-v1.md §7).
/// The vouched email goes in `email`, SY.identity's key for the person, where an email already
/// registered in the tenant merges. The candidate's email, when it gives one and it is another
/// one, is what the person typed: it goes in `claimed_email`, which SY.identity stores and shows
/// but never keys on or merges, so the answer is the same whether or not that email is known.
fn person_identification(
    candidate: IlkRegisterIdentityCandidate,
    vouched_email: Option<&str>,
) -> Value {
    let claimed_email = candidate
        .email
        .filter(|typed| !typed.trim().is_empty())
        .filter(|typed| {
            !vouched_email.is_some_and(|vouched| vouched.trim().eq_ignore_ascii_case(typed.trim()))
        });
    json!({
        "display_name": candidate.name,
        "email": vouched_email,
        "claimed_email": claimed_email,
        "phone": candidate.phone,
        "company_name": candidate.company_name,
        "attributes": candidate.attributes,
    })
}

/// Where a case's vouched email waits between turns: beside its thread state, under a key the
/// LLM's thread-state tools never reach (they are scoped to the case's `src_ilk` itself). Only a
/// handoff from an IO node writes it; a registration of the case forgets it.
fn vouched_email_key(src_ilk: &str) -> String {
    format!("vouched_email:{src_ilk}")
}

async fn read_vouched_email(
    store: &dyn ThreadStateStore,
    src_ilk: &str,
) -> fluxbee_ai_sdk::Result<Option<String>> {
    Ok(store
        .get(&vouched_email_key(src_ilk))
        .await?
        .and_then(|record| {
            record
                .data
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|email| !email.is_empty())
                .map(ToString::to_string)
        }))
}

/// Names of the identification fields that carry a value — what a log may say about the person.
fn present_identification_fields(identification: &Value) -> Vec<String> {
    identification
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .filter(|(_, value)| match value {
                    Value::Null => false,
                    Value::String(text) => !text.trim().is_empty(),
                    Value::Object(map) => !map.is_empty(),
                    _ => true,
                })
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default()
}

impl NodeBehavior {
    fn kind(&self) -> &'static str {
        match self {
            Self::Echo => "echo",
            Self::OpenAiChat(_) => "ai_chat",
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let log_filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_filter))
        .init();

    // Model D': SY.frontdesk.gov self-ILK is deterministic from its L2 name
    // (no SHM wait). Identity uses the same formula to seed SHM, so the
    // value matches what other nodes look up.
    let frontdesk_self_ilk_id = match fluxbee_sdk::load_hive_id(std::path::Path::new(
        &default_config_dir(),
    )) {
        Ok(hive_id) => {
            let l2 = format!("SY.frontdesk.gov@{hive_id}");
            let ilk = fluxbee_sdk::deterministic_system_ilk_id(&l2);
            tracing::info!(self_ilk_id = %ilk, "SY.frontdesk.gov self ILK computed deterministically");
            Some(ilk)
        }
        Err(err) => {
            tracing::warn!(error = %err, "SY.frontdesk.gov could not read hive.yaml to derive self ILK; identity-bearing outgoing calls will fail");
            None
        }
    };

    let args = parse_runner_args()?;
    let bootstrap_node = bootstrap_node_from_args(&args)?;
    run_unconfigured_bootstrap(bootstrap_node, frontdesk_self_ilk_id).await?;
    Ok(())
}

fn build_frontdesk_gov_rpc_profile() -> Result<OperationalRouteProfile, fluxbee_sdk::RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(fluxbee_ai_sdk::AI_RUNTIME_CHANNEL)
        .post_pending_rule(
            RouteMatch::Any,
            RouteTarget::Command(fluxbee_ai_sdk::AI_RUNTIME_CHANNEL),
        )
        .build()
}

fn vault_client_for(
    dispatcher: Arc<RouterDispatcher>,
    node_name: &str,
    self_ilk_id: Option<&str>,
) -> Option<VaultClient> {
    let ilk = self_ilk_id.map(str::trim).filter(|v| !v.is_empty())?;
    // The name must still be a full L2 name, but the vault is the motherbee's, whatever hive
    // this node runs on.
    node_name.split('@').nth(1).filter(|v| !v.is_empty())?;
    Some(VaultClient::for_primary(
        dispatcher,
        VaultCallerOwned::new(ilk.to_string(), node_name.to_string()),
    ))
}

async fn run_unconfigured_bootstrap(
    node: NodeSection,
    self_ilk_id: Option<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let node_name = node.name.clone();
    let dynamic_dir = PathBuf::from(node.dynamic_config_dir.clone());
    let thread_state_store = init_thread_state_store(&node_name, &dynamic_dir).await;
    let immediate_memory_store = init_immediate_memory_store(&node_name, &dynamic_dir).await;
    // SY.frontdesk.gov is an AUTONOMOUS system node — same pattern as SY.architect and SY.admin's
    // executor (build_architect_ai_runtime / refresh_architect_ai_runtime): its AI runtime is BAKED
    // (it is ALWAYS an ai_chat frontdesk — prompt via frontdesk_default_instructions, engine via
    // load_hive_ai_engine's hive.yaml-or-baked-fallback), and the ONLY external input is the AI token
    // in SY.vault. It reads NO spawn/persisted/CONFIG_SET config for the AI runtime. The token is
    // resolved after the dispatcher exists (boot_self_configure) and decides Configured (LLM
    // conversational path) vs Unconfigured (degraded — the deterministic JSON-handoff path still works
    // with no LLM). The baked behavior is Some in BOTH states; only the token toggles the gate.
    let baked_doc = materialize_effective_defaults(
        &node_name,
        EffectiveConfigDocument {
            node: Some(EffectiveNodeSection {
                config_dir: Some(node.config_dir.clone()),
                ..EffectiveNodeSection::default()
            }),
            behavior: EffectiveBehaviorSection {
                kind: "ai_chat".to_string(),
                ..EffectiveBehaviorSection::default()
            },
            ..EffectiveConfigDocument::default()
        },
    );
    let (behavior, boot_state, last_error) = match build_behavior_from_effective_config(&baked_doc)
    {
        // Behavior baked OK — boot Unconfigured; boot_self_configure flips to Configured when the vault
        // token is present, else stays Unconfigured (degraded: the deterministic handoff still works).
        Ok(behavior) => (Some(behavior), NodeLifecycleState::Unconfigured, None),
        // The baked behavior could not be built (e.g. hive.yaml missing/invalid) — a real
        // misconfiguration, so boot FAILED_CONFIG. The deterministic handoff still runs (it is gated
        // before the behavior); the LLM conversational path stays disabled.
        Err(err) => {
            tracing::warn!(
                node_name = %node_name,
                error = %err,
                "frontdesk-gov: baked ai_chat behavior could not be built (hive.yaml/engine?); booting FAILED_CONFIG (deterministic handoff still works, LLM path disabled)"
            );
            (
                None,
                NodeLifecycleState::FailedConfig,
                Some(invalid_ai_config_error(&err.to_string())),
            )
        }
    };
    let state = ControlPlaneState {
        current_state: boot_state,
        config_source: "baked",
        effective_config: Some(serde_json::to_value(&baked_doc).unwrap_or(Value::Null)),
        schema_version: 0,
        config_version: 0,
        last_error,
    };

    let runner_node_config = NodeConfig {
        name: node.name,
        router_socket: PathBuf::from(node.router_socket),
        uuid_persistence_dir: PathBuf::from(node.uuid_persistence_dir),
        uuid_mode: NodeUuidMode::Persistent,
        config_dir: PathBuf::from(node.config_dir),
        version: node.version,
    };
    tracing::info!(
        node_name = %node_name,
        "starting ai_node_runner bootstrap instance"
    );
    let gov_identity = gov_identity_config_from_env();
    let profile = build_frontdesk_gov_rpc_profile()
        .map_err(|err| format!("frontdesk-gov rpc profile invalid: {err}"))?;
    let dispatcher =
        RouterDispatcher::connect_with_retry(runner_node_config, Duration::from_secs(1), profile)
            .await?;
    tracing::info!(node_name = %node_name, "frontdesk-gov connected to router");
    let vault = vault_client_for(dispatcher.clone(), &node_name, self_ilk_id.as_deref());
    let gov_identity_bridge: Option<Arc<dyn IdentityCaller>> =
        Some(Arc::new(GovIdentityBridge::new(dispatcher.clone())));
    let usage = UsageRecorder::start(dispatcher.clone());
    let runtime_load = RuntimeLoad::new();
    let ai_node = GenericAiNode {
        node_name: node_name.clone(),
        self_ilk_id: self_ilk_id.clone(),
        behavior: Arc::new(RwLock::new(behavior)),
        thread_state_store,
        immediate_memory_store,
        gov_identity,
        gov_identity_bridge,
        register_retry: REGISTER_RETRY,
        ilk_tenant: identity_shm_ilk_tenant(&node_name),
        shm_read_retry: SHM_READ_RETRY,
        vault,
        control_plane: Arc::new(RwLock::new(state)),
        usage,
        ilks: identity_shm_ilks(&node_name),
        ed_language: people_folder_language(),
        outbox: Arc::new(runtime_load.outbox()),
        person_gates: PersonGates::default(),
        runtime_load,
    };
    // Now that the dispatcher/vault exist, resolve the AI token from SY.vault, waiting for a vault
    // that does not answer yet (up to VAULT_BOOT_WAIT, FINDINGS A-141), and flip to Configured
    // when present (autonomous SY.* pattern, cf. build_architect_ai_runtime). No token => stay
    // Unconfigured (degraded — the deterministic handoff still works).
    ai_node.boot_self_configure().await;
    let runtime = node_runtime(dispatcher, ai_node);
    // Its replies carry its own ILK (docs/router-stream-v1.md §6.2); a SY unit has no
    // FLUXBEE_NODE_ILK_ID, so the default would leave them without one.
    runtime
        .run_with_config(RuntimeConfig {
            self_ilk_id: self_ilk_id.clone(),
            ..RuntimeConfig::default()
        })
        .await?;
    Ok(())
}

/// The node on its AI runtime, which counts its load into the node's own `runtime_load`, the one
/// its `NODE_STATUS_GET` answer reads (FINDINGS A-290): the runner builds its runtime this way
/// alone, so the node and its runtime never hold two loads.
fn node_runtime(
    dispatcher: Arc<RouterDispatcher>,
    node: GenericAiNode,
) -> NodeRuntime<GenericAiNode> {
    let load = node.runtime_load.clone();
    NodeRuntime::new(dispatcher, node).with_load(load)
}

#[derive(Debug, Default)]
struct BootstrapArgs {
    node_name: Option<String>,
    version: Option<String>,
    router_socket: Option<String>,
    uuid_persistence_dir: Option<String>,
    config_dir: Option<String>,
    dynamic_config_dir: Option<String>,
}

fn parse_runner_args() -> Result<BootstrapArgs, Box<dyn std::error::Error + Send + Sync>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut parsed = BootstrapArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--node-name" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --node-name".to_string().into());
                };
                parsed.node_name = Some(value.clone());
                i += 2;
            }
            "--version" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --version".to_string().into());
                };
                parsed.version = Some(value.clone());
                i += 2;
            }
            "--router-socket" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --router-socket".to_string().into());
                };
                parsed.router_socket = Some(value.clone());
                i += 2;
            }
            "--uuid-persistence-dir" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --uuid-persistence-dir"
                        .to_string()
                        .into());
                };
                parsed.uuid_persistence_dir = Some(value.clone());
                i += 2;
            }
            "--config-dir" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --config-dir".to_string().into());
                };
                parsed.config_dir = Some(value.clone());
                i += 2;
            }
            "--dynamic-config-dir" => {
                let Some(value) = args.get(i + 1) else {
                    return Err("missing value after --dynamic-config-dir"
                        .to_string()
                        .into());
                };
                parsed.dynamic_config_dir = Some(value.clone());
                i += 2;
            }
            other => {
                return Err(format!("unknown argument: {other}").into());
            }
        }
    }

    Ok(parsed)
}

fn bootstrap_node_from_args(
    args: &BootstrapArgs,
) -> Result<NodeSection, Box<dyn std::error::Error + Send + Sync>> {
    let config_dir = args
        .config_dir
        .clone()
        .or_else(|| std::env::var("AI_CONFIG_DIR").ok())
        .unwrap_or_else(default_config_dir);
    let dynamic_config_dir = args
        .dynamic_config_dir
        .clone()
        .or_else(|| std::env::var("AI_DYNAMIC_CONFIG_DIR").ok())
        .unwrap_or_else(default_dynamic_config_dir);
    let mut node_name_source = "args_or_env";
    let name = args
        .node_name
        .clone()
        .or_else(|| {
            let resolved = managed_node_name("", &["AI_NODE_NAME", "NODE_NAME"]);
            if resolved.trim().is_empty() {
                None
            } else {
                Some(resolved)
            }
        })
        .or_else(|| {
            let inferred = infer_frontdesk_node_name_from_hive(PathBuf::from(&config_dir).as_path());
            if inferred.is_some() {
                node_name_source = "hive_yaml";
            }
            inferred
        })
        .ok_or_else(|| {
            "pass --node-name (or FLUXBEE_NODE_NAME/AI_NODE_NAME env var), or provide hive.yaml with hive_id for SY.frontdesk.gov bootstrap".to_string()
        })?;
    tracing::info!(
        node_name = %name,
        node_name_source,
        config_dir = %config_dir,
        dynamic_config_dir = %dynamic_config_dir,
        "resolved SY.frontdesk.gov bootstrap node"
    );
    Ok(NodeSection {
        name,
        version: args
            .version
            .clone()
            .or_else(|| std::env::var("AI_NODE_VERSION").ok())
            .unwrap_or_else(default_version),
        router_socket: args
            .router_socket
            .clone()
            .or_else(|| std::env::var("AI_ROUTER_SOCKET").ok())
            .unwrap_or_else(default_router_socket),
        uuid_persistence_dir: args
            .uuid_persistence_dir
            .clone()
            .or_else(|| std::env::var("AI_UUID_PERSISTENCE_DIR").ok())
            .unwrap_or_else(default_state_dir),
        config_dir: args.config_dir.clone().unwrap_or(config_dir),
        dynamic_config_dir: args
            .dynamic_config_dir
            .clone()
            .unwrap_or(dynamic_config_dir),
    })
}

fn infer_frontdesk_node_name_from_hive(config_dir: &std::path::Path) -> Option<String> {
    let raw = fs::read_to_string(config_dir.join("hive.yaml")).ok()?;
    let hive: FrontdeskBootstrapHiveFile = serde_yaml::from_str(&raw).ok()?;
    let hive_id = hive.hive_id.trim();
    if hive_id.is_empty() {
        return None;
    }
    tracing::info!(
        hive_id,
        config_dir = %config_dir.display(),
        "bootstrapping SY.frontdesk.gov node_name from hive.yaml"
    );
    Some(format!("SY.frontdesk.gov@{hive_id}"))
}

fn build_behavior_from_effective_config(
    config: &EffectiveConfigDocument,
) -> Result<NodeBehavior, Box<dyn std::error::Error + Send + Sync>> {
    let config_dir = config
        .node
        .as_ref()
        .and_then(|node| node.config_dir.as_deref())
        .unwrap_or("/etc/fluxbee");
    let engine = load_hive_ai_engine(config_dir)?;
    let behavior = &config.behavior;
    let kind = behavior.kind.as_str();
    if kind.is_empty() {
        return Err("missing behavior.kind in effective config"
            .to_string()
            .into());
    }

    match kind {
        "echo" => Ok(NodeBehavior::Echo),
        "ai_chat" => {
            let instructions = extract_instructions_from_effective_config(behavior)
                .or_else(|| Some(frontdesk_default_instructions()));
            let model_settings = extract_model_settings_from_effective_config(behavior);
            let base_url = behavior.base_url.clone();
            let immediate_memory = config
                .runtime
                .as_ref()
                .and_then(|runtime| runtime.immediate_memory.clone())
                .unwrap_or_default();
            let multimodal = behavior
                .multimodal
                .unwrap_or_else(default_multimodal_for_runtime);

            Ok(NodeBehavior::OpenAiChat(OpenAiChatRuntime {
                provider: engine.provider,
                model: engine.model,
                instructions,
                model_settings,
                base_url,
                immediate_memory,
                multimodal,
            }))
        }
        other => Err(format!("unsupported behavior.kind '{other}'").into()),
    }
}

/// The frontdesk's provider and model, read at its start: the installation file's once the hive
/// holds one, its hive.yaml's until then (docs/hive-config-update-v1.md §4), logged with where they
/// came from. A file that is there and that no reader can use is an error, never a fallback to
/// hive.yaml: the frontdesk boots FAILED_CONFIG with it.
fn load_hive_ai_engine(
    config_dir: &str,
) -> Result<fluxbee_ai_sdk::EffectiveAiEngine, Box<dyn std::error::Error + Send + Sync>> {
    let raw = fs::read_to_string(PathBuf::from(config_dir).join("hive.yaml"))?;
    let hive: FrontdeskBootstrapHiveFile = serde_yaml::from_str(&raw)?;
    let settings = frontdesk_ai_settings(&hive).map_err(plain_ai_error)?;
    let engine = settings
        .ai
        .as_ref()
        .map(HiveAiConfig::effective)
        .transpose()
        .map_err(plain_ai_error)?
        .unwrap_or_else(HiveAiConfig::fallback);
    tracing::info!(
        source = %frontdesk_ai_source_label(&settings.source),
        provider = %engine.provider,
        model = %engine.model,
        "SY.frontdesk.gov ai settings"
    );
    Ok(engine)
}

/// The hive's `ai` for the frontdesk: the installation file's under its dist once the hive holds
/// one, else hive.yaml's, typed only then.
fn frontdesk_ai_settings(hive: &FrontdeskBootstrapHiveFile) -> fluxbee_ai_sdk::Result<AiSettings> {
    let dist_root = hive
        .dist
        .as_ref()
        .and_then(|dist| dist.path.as_deref())
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or(DEFAULT_DIST_ROOT);
    ai_settings_at(&installation_file_path(Path::new(dist_root)), || {
        hive.ai
            .as_ref()
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_yaml::from_value::<HiveAiConfig>(value.clone())
                    .map_err(|err| AiSdkError::Protocol(format!("hive.yaml's ai: {err}")))
            })
            .transpose()
    })
}

/// Where the frontdesk's `ai` came from, for its log line.
fn frontdesk_ai_source_label(source: &AiSettingsSource) -> String {
    match source {
        AiSettingsSource::Installation { version, sha256 } => format!(
            "installation file v{version} (sha256 {})",
            sha256.get(..12).unwrap_or(sha256)
        ),
        AiSettingsSource::HiveYaml => {
            "hive.yaml: this hive holds no installation file yet".to_string()
        }
    }
}

/// An AI SDK error in its own words, without the "protocol error:" its Display adds.
fn plain_ai_error(err: AiSdkError) -> Box<dyn std::error::Error + Send + Sync> {
    match err {
        AiSdkError::Protocol(detail) => detail.into(),
        other => other.to_string().into(),
    }
}

/// Model D' — extract the openai api_key from a vault `value`. Vault may
/// return either a bare string or an object with `api_key` field; both are
/// accepted (matches what SY consumers do).
fn extract_openai_api_key_from_value(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) {
        return Some(s.to_string());
    }
    value
        .get("api_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

/// Model D' (cf. `reject_architect_secret_fields`): SY.frontdesk.gov accepts NO config on CONFIG_SET —
/// its behavior is baked (ai_chat + the frontdesk prompt), its provider/model are the installation's,
/// and its credential lives in SY.vault. Every field under `config` is refused (`behavior` with the
/// prompt, `runtime`, any other); an empty `config` is the vault re-resolve trigger. Without the
/// `config` wrapper, the known fields are looked for next to the request's own. Returns the first
/// offending field, if any.
fn frontdesk_rejected_config_field(payload: &Value) -> Option<String> {
    match payload.get("config") {
        Some(config) => config
            .as_object()
            .and_then(|config| config.keys().next())
            .map(|key| format!("config.{key}")),
        None => [
            "ai",
            "ai_providers",
            "behavior",
            "runtime",
            "api_key",
            "api_key_ref",
        ]
        .into_iter()
        .find(|key| payload.get(*key).is_some())
        .map(|key| format!("config.{key}")),
    }
}

fn materialize_effective_defaults(
    node_name: &str,
    mut config: EffectiveConfigDocument,
) -> EffectiveConfigDocument {
    if config.node.is_none() {
        config.node = Some(EffectiveNodeSection::default());
    }
    if let Some(node) = config.node.as_mut() {
        if node.name.is_none() {
            node.name = Some(node_name.to_string());
        }
    }
    if config.runtime.is_none() {
        config.runtime = Some(EffectiveRuntimeSection::default());
    }
    if let Some(runtime) = config.runtime.as_mut() {
        materialize_runtime_defaults(runtime);
    }
    if config.behavior.kind.eq_ignore_ascii_case("ai_chat") {
        if config.behavior.instructions.is_none() {
            config.behavior.instructions = Some(frontdesk_default_instructions_snapshot());
        }
        if config.behavior.multimodal.is_none() {
            config.behavior.multimodal = Some(default_multimodal_for_runtime());
        }
    }
    config
}

fn materialize_runtime_defaults(runtime: &mut EffectiveRuntimeSection) {
    if runtime.immediate_memory.is_none() {
        runtime.immediate_memory = Some(ImmediateMemorySection::default());
    }
}

/// The control verbs the frontdesk answers. Each one runs only from the node that sends it
/// (`control_request`).
const CONTROL_VERBS: [&str; 5] = [
    MSG_NODE_STATUS_GET,
    MSG_CONFIG_SET,
    MSG_CONFIG_GET,
    MSG_PING,
    MSG_STATUS,
];

/// A message for the control plane, never for the model: a `system` or an `admin` one. Which of
/// them run is `handle_control_plane`'s to say.
fn is_control_plane(msg: &Message) -> bool {
    msg.meta.msg_type.eq_ignore_ascii_case("system")
        || msg.meta.msg_type.eq_ignore_ascii_case("admin")
}

fn build_control_plane_response(msg: &Message, response_msg: &str, payload: Value) -> Message {
    let mut response = build_reply_message_runtime_src(msg, payload);
    response.meta.msg = Some(response_msg.to_string());
    response
}

/// `NODE_STATUS_GET`'s answer: the SDK's managed answer for the config state, then the AI
/// runtime's load, when the runtime runs (FINDINGS A-290): `extensions.ai_runtime`, and `DEGRADED`
/// with `last_error` `ai_runtime_saturated` while the runtime turned work away in its last window
/// (`RuntimeLoadSnapshot::add_to_status`): a turn refused `ai_runtime_busy`, or a handoff or a
/// control request dropped with every place of its direct lane taken.
fn node_status_payload(
    state: NodeLifecycleState,
    last_error: Option<&ControlPlaneErrorInfo>,
    load: Option<RuntimeLoadSnapshot>,
) -> Value {
    let mut payload = build_node_status_response_payload(state, last_error);
    if let Some(load) = load {
        load.add_to_status(&mut payload);
    }
    payload
}

fn redact_secrets(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut output = serde_json::Map::new();
            for (k, v) in map {
                if k.eq_ignore_ascii_case("api_key") {
                    output.insert(k.clone(), Value::String("***REDACTED***".to_string()));
                } else {
                    output.insert(k.clone(), redact_secrets(v));
                }
            }
            Value::Object(output)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_secrets).collect()),
        _ => value.clone(),
    }
}

fn extract_instructions_from_effective_config(
    behavior: &EffectiveBehaviorSection,
) -> Option<String> {
    behavior.instructions.as_ref().and_then(|v| {
        if let Some(inline) = v.as_str() {
            return Some(inline.to_string());
        }
        v.get("value")
            .and_then(Value::as_str)
            .map(ToString::to_string)
    })
}

fn extract_model_settings_from_effective_config(
    behavior: &EffectiveBehaviorSection,
) -> ModelSettings {
    behavior
        .model_settings
        .as_ref()
        .map(|settings| ModelSettings {
            temperature: settings.temperature,
            top_p: settings.top_p,
            max_output_tokens: settings.max_output_tokens,
        })
        .unwrap_or_default()
}

/// The provider's error status in `err`, if that is what it is.
fn provider_error_of(err: &fluxbee_ai_sdk::errors::AiSdkError) -> Option<&ProviderError> {
    match err {
        fluxbee_ai_sdk::errors::AiSdkError::Provider(provider) => Some(provider),
        _ => None,
    }
}

fn build_frontdesk_result_reply(
    msg: &Message,
    payload: FrontdeskResultPayload,
) -> fluxbee_ai_sdk::Result<Message> {
    let value = if let Some(contract) = extract_response_envelope(&msg.meta)? {
        validate_frontdesk_response_envelope(&contract)?;
        build_text_response(serde_json::to_string(
            &frontdesk_structured_response_payload(&payload, &contract),
        )?)?
    } else {
        build_text_response(payload.human_message.clone())?
    };
    let mut reply = build_reply_message_runtime_src(msg, value);
    set_reply_act(&mut reply, frontdesk_trace_act(&payload));
    Ok(reply)
}

/// What the frontdesk did, for its entry in the message's trace (docs/message-trace-v1.md §5):
/// whether it assigned the person an identity, once it decided, and its result's code. While it
/// still collects the data, the code alone.
fn frontdesk_trace_act(payload: &FrontdeskResultPayload) -> Vec<String> {
    let decision = match payload.status.as_str() {
        "ok" => Some("identity_assigned"),
        "error" => Some("identity_not_assigned"),
        _ => None,
    };
    decision
        .map(ToString::to_string)
        .into_iter()
        .chain(Some(payload.result_code.to_ascii_lowercase()))
        .filter(|word| !word.is_empty())
        .collect()
}

fn validate_frontdesk_response_envelope(contract: &Value) -> fluxbee_ai_sdk::Result<()> {
    let contract_obj = contract.as_object().ok_or_else(|| {
        fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
            detail: "response envelope must be a JSON object".to_string(),
        }
    })?;
    let kind = contract_obj
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(
            || fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: "response envelope.kind is required".to_string(),
            },
        )?;
    if kind != "json_object_v1" {
        return Err(
            fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: format!("unsupported response envelope kind: {kind}"),
            },
        );
    }

    let properties = contract_obj
        .get("properties")
        .and_then(Value::as_object)
        .ok_or_else(
            || fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: "response envelope.properties is required".to_string(),
            },
        )?;
    let required = contract_obj
        .get("required")
        .and_then(Value::as_array)
        .ok_or_else(
            || fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: "response envelope.required is required".to_string(),
            },
        )?;

    for field in required {
        let field_name = field.as_str().ok_or_else(|| {
            fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: "response envelope.required entries must be strings".to_string(),
            }
        })?;
        if !properties.contains_key(field_name) {
            return Err(
                fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                    detail: format!(
                    "required field '{field_name}' is missing from response envelope.properties"
                ),
                },
            );
        }
    }

    for (field_name, field_schema) in properties {
        let field_obj = field_schema.as_object().ok_or_else(|| {
            fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: format!("response envelope.properties.{field_name} must be an object"),
            }
        })?;
        let field_type = field_obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(
                || fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                    detail: format!("response envelope.properties.{field_name}.type is required"),
                },
            )?;
        let supported = match field_name.as_str() {
            "success" => field_type == "boolean",
            "human_message" => field_type == "string",
            "error_code" => field_type == "string",
            "ilk_id" => field_type == "string",
            "merged" => field_type == "boolean",
            _ => false,
        };
        if !supported {
            return Err(fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract {
                detail: format!(
                    "frontdesk cannot satisfy response envelope field '{field_name}' with type '{field_type}'"
                ),
            });
        }
    }

    Ok(())
}

/// The structured verdict, with the optional fields the caller's contract asks for: `ilk_id` is the
/// ILK the person ended up on (after a merge, the one that already had the email, not the
/// temporary), and `merged` says that happened.
fn frontdesk_structured_response_payload(
    payload: &FrontdeskResultPayload,
    contract: &Value,
) -> Value {
    let requested = |field: &str| {
        contract
            .get("properties")
            .and_then(Value::as_object)
            .is_some_and(|properties| properties.contains_key(field))
    };
    let success = payload.status == "ok";
    let error_code = if success {
        None
    } else {
        Some(match payload.result_code.as_str() {
            "MISSING_REQUIRED_FIELDS" => "missing_required_fields",
            "IN_CONVERSATION" => "in_conversation",
            "INVALID_REQUEST" => "invalid_request",
            "IDENTITY_UNAVAILABLE" => "identity_unavailable",
            "TENANT_UNRESOLVED" => "tenant_unresolved",
            "TENANT_NOT_REGISTRABLE" => "tenant_not_registrable",
            "REGISTER_FAILED" => "register_failed",
            _ => "unknown",
        })
    };
    let mut obj = serde_json::Map::new();
    obj.insert("success".to_string(), Value::Bool(success));
    obj.insert(
        "human_message".to_string(),
        Value::String(payload.human_message.clone()),
    );
    if let Some(error_code) = error_code {
        obj.insert(
            "error_code".to_string(),
            Value::String(error_code.to_string()),
        );
    }
    if requested("ilk_id") {
        if let Some(ilk_id) = payload.ilk_id.as_deref().filter(|id| !id.is_empty()) {
            obj.insert("ilk_id".to_string(), Value::String(ilk_id.to_string()));
        }
    }
    if requested("merged") {
        obj.insert(
            "merged".to_string(),
            Value::Bool(payload.result_code == "MERGED"),
        );
    }
    Value::Object(obj)
}

fn frontdesk_missing_fields(name: Option<&str>, email: Option<&str>) -> Vec<String> {
    let mut missing = Vec::new();
    if name.map(|value| value.trim().is_empty()).unwrap_or(true) {
        missing.push("display_name".to_string());
    }
    if email.map(|value| value.trim().is_empty()).unwrap_or(true) {
        missing.push("email".to_string());
    }
    missing
}

/// What a handoff without the required data answers. Like every fixed text the frontdesk sends, it
/// is English (FINDINGS A-214); the conversation's text is the model's, in the person's language.
fn frontdesk_missing_fields_message(missing_fields: &[String]) -> String {
    match missing_fields {
        [field] if field == "display_name" => {
            "I need your name to continue with the registration.".to_string()
        }
        [field] if field == "email" => {
            "I need your email to continue with the registration.".to_string()
        }
        _ => "I need your name and your email to continue with the registration.".to_string(),
    }
}

fn build_frontdesk_result_from_register_response(
    register_payload: &Value,
    src_ilk: Option<String>,
) -> FrontdeskResultPayload {
    let status = register_payload
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("error");
    if status.eq_ignore_ascii_case("ok") {
        let identity = register_payload.get("identity_payload");
        let merged = identity
            .and_then(|value| value.get("merged"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut payload = if merged {
            frontdesk_result_payload(
                "ok",
                "MERGED",
                "You were already registered with that email: this channel is now linked to your registration.",
            )
        } else {
            frontdesk_result_payload("ok", "REGISTERED", "Registration completed successfully.")
        };
        // The ilk the person ended on, as SY.identity answered: after a merge it is not src_ilk.
        payload.ilk_id = identity
            .and_then(|value| value.get("ilk_id"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or(src_ilk);
        payload.tenant_id = identity
            .and_then(|value| value.get("tenant_id"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        payload.registration_status = Some("complete".to_string());
        return payload;
    }

    let error_code = register_payload
        .get("error_code")
        .and_then(Value::as_str)
        .unwrap_or("IDENTITY_ERROR");
    // Only a transient failure is IDENTITY_UNAVAILABLE: the tool already retried it, and the case
    // stays open for another attempt. A code SY.identity answered with is a final verdict
    // (TENANT_PENDING, ILK_DELETED, SYSTEM_ILK_PROTECTED, DUPLICATE_EMAIL, ...) and keeps its own
    // error_code.
    let (result_code, human_message) = if identity_error_is_transient(error_code) {
        (
            "IDENTITY_UNAVAILABLE",
            "I could not complete the registration right now. Please try again in a moment.",
        )
    } else if error_code == CASE_TENANT_MISSING {
        // No tenant for the case: nothing to register into, and the frontdesk creates none.
        (
            "TENANT_UNRESOLVED",
            "I could not complete the registration: this contact has no organization assigned.",
        )
    } else if error_code == TENANT_ROOT_NOT_REGISTRABLE {
        // The case is of the root tenant, where nobody registers: the same final answer whether
        // the frontdesk saw it or SY.identity did.
        (
            "TENANT_NOT_REGISTRABLE",
            "I cannot complete the registration through this channel: it does not belong to any organization.",
        )
    } else if error_code.starts_with("INVALID_")
        || matches!(
            error_code,
            "missing_src_ilk" | "invalid_identity_candidate" | CASE_TENANT_MISMATCH
        )
    {
        ("INVALID_REQUEST", "I could not complete the registration.")
    } else {
        ("REGISTER_FAILED", "I could not complete the registration.")
    };
    let mut payload = frontdesk_result_payload("error", result_code, human_message);
    payload.error_code = Some(error_code.to_string());
    payload.error_detail = register_payload
        .get("message")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    payload.ilk_id = src_ilk;
    payload.registration_status = Some("temporary".to_string());
    payload
}

fn infer_state_dir_from_dynamic(dynamic_config_dir: &std::path::Path) -> PathBuf {
    dynamic_config_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("/var/lib/fluxbee/state"))
}

fn sanitize_storage_key(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            output.push(ch);
        } else {
            output.push('_');
        }
    }
    if output.is_empty() {
        "ai-node".to_string()
    } else {
        output
    }
}

async fn init_thread_state_store(
    node_name: &str,
    dynamic_config_dir: &std::path::Path,
) -> Option<Arc<dyn ThreadStateStore>> {
    let state_dir = infer_state_dir_from_dynamic(dynamic_config_dir);
    let store_root = LanceDbThreadStateStore::path_for_node(&state_dir, node_name);
    let store = LanceDbThreadStateStore::new(store_root);
    match store.ensure_ready().await {
        Ok(()) => {
            tracing::info!(
                node_name = %node_name,
                path = %store.root_dir().display(),
                "thread state store ready"
            );
            Some(Arc::new(store))
        }
        Err(err) => {
            tracing::warn!(
                node_name = %node_name,
                error = %err,
                "thread state store unavailable; continuing in degraded mode"
            );
            None
        }
    }
}

async fn init_immediate_memory_store(
    node_name: &str,
    dynamic_config_dir: &std::path::Path,
) -> Option<Arc<ImmediateMemoryStore>> {
    let state_dir = infer_state_dir_from_dynamic(dynamic_config_dir);
    let store_root = ImmediateMemoryStore::path_for_node(&state_dir, node_name);
    let store = ImmediateMemoryStore::new(store_root);
    match store.ensure_ready().await {
        Ok(()) => {
            tracing::info!(
                node_name = %node_name,
                path = %store.root_dir().display(),
                "immediate memory store ready"
            );
            Some(Arc::new(store))
        }
        Err(err) => {
            tracing::warn!(
                node_name = %node_name,
                error = %err,
                "immediate memory store unavailable; continuing without immediate persistence"
            );
            None
        }
    }
}

fn prune_recent_interactions(
    interactions: Vec<fluxbee_ai_sdk::ImmediateInteraction>,
    max_items: usize,
) -> Vec<fluxbee_ai_sdk::ImmediateInteraction> {
    if max_items == 0 {
        return Vec::new();
    }
    let len = interactions.len();
    let keep_from = len.saturating_sub(max_items);
    interactions.into_iter().skip(keep_from).collect()
}

fn trim_summary(
    mut summary: fluxbee_ai_sdk::ConversationSummary,
    max_chars: usize,
) -> fluxbee_ai_sdk::ConversationSummary {
    summary.goal = summary.goal.map(|v| trim_chars(&v, max_chars));
    summary.current_focus = summary.current_focus.map(|v| trim_chars(&v, max_chars));
    summary.decisions = summary
        .decisions
        .into_iter()
        .map(|v| trim_chars(&v, max_chars))
        .collect();
    summary.confirmed_facts = summary
        .confirmed_facts
        .into_iter()
        .map(|v| trim_chars(&v, max_chars))
        .collect();
    summary.open_questions = summary
        .open_questions
        .into_iter()
        .map(|v| trim_chars(&v, max_chars))
        .collect();
    summary
}

fn trim_chars(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out = String::new();
    for ch in value.chars().take(max_chars) {
        out.push(ch);
    }
    out
}

fn extract_thread_id(msg: &Message) -> Option<String> {
    msg.meta
        .thread_id
        .as_deref()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn extract_src_ilk(msg: &Message) -> Option<String> {
    msg.meta
        .src_ilk
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

/// The IO sender's kind only: its id is the person's handle (a phone number, a user id).
fn incoming_sender_kind(msg: &Message) -> Option<String> {
    msg.meta
        .context
        .as_ref()?
        .get("io")?
        .get("sender")?
        .get("kind")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    /// The contract the IO producers send (io_common::frontdesk_gate::frontdesk_response_contract).
    fn producer_contract() -> Value {
        json!({
            "kind": "json_object_v1",
            "required": ["success", "human_message"],
            "properties": {
                "success": {"type": "boolean"},
                "human_message": {"type": "string"},
                "error_code": {"type": "string"},
                "ilk_id": {"type": "string"},
                "merged": {"type": "boolean"}
            }
        })
    }

    use super::*;
    use fluxbee_ai_sdk::{extract_text, Destination, Meta, Routing, REGISTRATION_REQUEST_MSG};
    use gov_common::frontdesk_contract::FRONTDESK_RESULT_PAYLOAD_TYPE;
    use std::fs;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::sync::{Mutex, OnceLock};
    use tokio::sync::RwLock;

    /// The frontdesk's entry in the message's trace says whether it assigned the person an identity,
    /// once it decided, with its result's code (docs/message-trace-v1.md §5).
    #[test]
    fn the_frontdesks_reply_notes_whether_it_assigned_an_identity() {
        let act = |status: &str, code: &str| {
            let mut reply = build_frontdesk_result_reply(
                &sample_request(),
                frontdesk_result_payload(status, code, "hello"),
            )
            .expect("a reply");
            fluxbee_ai_sdk::take_reply_act(&mut reply)
        };
        assert_eq!(act("ok", "REGISTERED"), ["identity_assigned", "registered"]);
        assert_eq!(act("ok", "MERGED"), ["identity_assigned", "merged"]);
        assert_eq!(
            act("error", "REGISTER_FAILED"),
            ["identity_not_assigned", "register_failed"]
        );
        assert_eq!(act("needs_input", "IN_CONVERSATION"), ["in_conversation"]);
    }

    /// A NODE_STATUS_GET from the orchestrator of the frontdesk's hive, the one that sends it.
    fn sample_request() -> Message {
        Message {
            routing: Routing {
                src: "SY.orchestrator@motherbee".to_string(),
                src_l2_name: Some("SY.orchestrator@motherbee".to_string()),
                dst: Destination::Unicast("SY.frontdesk.gov@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-123".to_string(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some(MSG_NODE_STATUS_GET.to_string()),
                src_ilk: None,
                scope: None,
                target: None,
                action: None,
                priority: None,
                context: None,
                ..Meta::default()
            },
            payload: json!({}),
        }
    }

    #[test]
    fn control_plane_response_keeps_trace_id_and_replies_to_request_src() {
        let req = sample_request();
        let res = build_control_plane_response(
            &req,
            MSG_NODE_STATUS_GET_RESPONSE,
            json!({"status":"ok","health_state":"HEALTHY"}),
        );

        assert_eq!(res.routing.trace_id, req.routing.trace_id);
        assert!(matches!(
            res.routing.dst,
            Destination::Unicast(ref dst) if dst == &req.routing.src
        ));
    }

    #[test]
    fn control_plane_response_sets_expected_msg_name() {
        let req = sample_request();
        let res = build_control_plane_response(
            &req,
            MSG_NODE_STATUS_GET_RESPONSE,
            json!({"status":"ok","health_state":"HEALTHY"}),
        );
        assert_eq!(res.meta.msg.as_deref(), Some(MSG_NODE_STATUS_GET_RESPONSE));
    }

    /// `REGISTER_RETRY`'s attempts without its waits.
    const NO_WAIT_RETRY: RegisterRetry = RegisterRetry {
        backoff: &[Duration::ZERO; REGISTER_RETRY.backoff.len()],
        deadline: Duration::from_secs(60),
        min_attempt: REGISTER_RETRY.min_attempt,
    };

    /// `SHM_READ_RETRY`'s reads without its waits.
    const NO_WAIT_SHM_RETRY: ShmReadRetry = ShmReadRetry {
        backoff: &[Duration::ZERO; SHM_READ_RETRY.backoff.len()],
    };

    fn test_node() -> GenericAiNode {
        let gov_identity = GovIdentityConfig::default();
        GenericAiNode {
            node_name: "SY.frontdesk.gov@motherbee".to_string(),
            self_ilk_id: None,
            behavior: Arc::new(RwLock::new(None)),
            thread_state_store: None,
            immediate_memory_store: None,
            gov_identity,
            gov_identity_bridge: None,
            register_retry: NO_WAIT_RETRY,
            ilk_tenant: test_ilk_tenant(),
            shm_read_retry: NO_WAIT_SHM_RETRY,
            vault: None,
            control_plane: Arc::new(RwLock::new(ControlPlaneState::default())),
            usage: UsageRecorder::disabled(),
            runtime_load: RuntimeLoad::new(),
            ilks: Arc::new(|| Ok::<Vec<fluxbee_sdk::IdentityIlkOption>, String>(Vec::new())),
            ed_language: Arc::new(|_: &fluxbee_sdk::IdentityIlkOption| None::<String>),
            outbox: Arc::new(SentRecord::default()),
            person_gates: PersonGates::default(),
        }
    }

    /// Health follows the AI gate: HEALTHY only when the conversation can run; DEGRADED, never
    /// ERROR, without a key or with a bad hive.yaml `ai` section, and the reason in `last_error`.
    #[tokio::test]
    async fn node_status_get_health_follows_the_ai_gate() {
        let node = test_node();
        let status = |response: Option<Message>| response.expect("status response").payload;

        // No key in SY.vault: the gate stays closed (test_node has no vault client).
        *node.behavior.write().await = Some(NodeBehavior::Echo);
        assert!(!node.refresh_ai_gate(VaultWait::Once).await);
        let no_key = status(
            node.handle_control_plane(sample_request())
                .await
                .expect("control plane"),
        );
        assert_eq!(no_key["health_state"], json!("DEGRADED"));
        assert_eq!(no_key["lifecycle_state"], json!("UNCONFIGURED"));
        assert_eq!(no_key["last_error"]["code"], json!("missing_secret"));

        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::FailedConfig;
            state.last_error = Some(invalid_ai_config_error("invalid ai section"));
        }
        let bad_hive = status(
            node.handle_control_plane(sample_request())
                .await
                .expect("control plane"),
        );
        assert_eq!(bad_hive["health_state"], json!("DEGRADED"));
        assert_eq!(bad_hive["lifecycle_state"], json!("FAILED_CONFIG"));
        assert_eq!(bad_hive["last_error"]["code"], json!("invalid_ai_config"));

        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
            state.last_error = None;
        }
        let configured = status(
            node.handle_control_plane(sample_request())
                .await
                .expect("control plane"),
        );
        assert_eq!(configured["health_state"], json!("HEALTHY"));
        assert_eq!(configured["lifecycle_state"], json!("CONFIGURED"));
        assert!(configured.get("last_error").is_none());
    }

    /// A-290: the runner puts the frontdesk on its runtime with one load (`node_runtime`): once
    /// the runtime runs, its status, asked through that runtime, carries the runtime's own load,
    /// the bounds it was started with included. A runtime given no load, or another one, leaves
    /// the status without it.
    #[tokio::test]
    async fn the_status_reads_the_load_of_the_runtime_the_node_runs_on() {
        let (dispatcher, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
            "SY.frontdesk.gov@motherbee",
            build_frontdesk_gov_rpc_profile().expect("rpc profile"),
        );
        let config = RuntimeConfig {
            worker_pool_size: 3,
            queue_capacity: 7,
            self_ilk_id: None,
            ..RuntimeConfig::default()
        };
        let running = tokio::spawn(node_runtime(dispatcher, test_node()).run_with_config(config));
        harness
            .inject(sample_request())
            .await
            .expect("the status request");
        let answer = harness
            .next_outgoing_within(Duration::from_secs(10))
            .await
            .expect("the status");
        running.abort();
        assert_eq!(
            answer.meta.msg.as_deref(),
            Some(MSG_NODE_STATUS_GET_RESPONSE)
        );
        let load = &answer.payload["extensions"]["ai_runtime"];
        assert_eq!(load["state"], json!("serving"), "{}", answer.payload);
        assert_eq!(load["model_workers"], json!(3));
        assert_eq!(load["queue_capacity"], json!(7));
        // The status request itself runs on the direct lane.
        assert_eq!(load["direct_running"], json!(1));
    }

    /// A-290: the status reports the AI runtime's load once the runtime runs, as
    /// `extensions.ai_runtime`; while it turned work away in its last window (a handoff dropped
    /// here), a CONFIGURED frontdesk reads DEGRADED with `last_error` `ai_runtime_saturated`, and
    /// one without its key keeps `missing_secret`. Before the runtime runs, the managed answer
    /// alone.
    #[test]
    fn node_status_reports_the_ai_runtimes_load() {
        let saturated = RuntimeLoadSnapshot {
            state: fluxbee_ai_sdk::RuntimeLoadState::Saturated,
            window_s: 30,
            last_turned_away_ms_ago: Some(800),
            model_workers: 4,
            model_workers_busy: 0,
            turns_waiting: 0,
            queue_capacity: 128,
            direct_capacity: 64,
            direct_running: 8,
            turns_refused: 0,
            direct_dropped: 3,
            busy_answers_dropped: 0,
            replies_too_large: 0,
        };
        let busy = node_status_payload(
            NodeLifecycleState::Configured,
            None,
            Some(saturated.clone()),
        );
        assert_eq!(busy["health_state"], json!("DEGRADED"));
        assert_eq!(busy["last_error"]["code"], json!("ai_runtime_saturated"));
        assert_eq!(busy["extensions"]["ai_runtime"]["direct_dropped"], json!(3));

        let no_key = node_status_payload(
            NodeLifecycleState::Unconfigured,
            Some(&ControlPlaneErrorInfo {
                code: "missing_secret".to_string(),
                message: "no AI key in SY.vault".to_string(),
            }),
            Some(saturated),
        );
        assert_eq!(no_key["health_state"], json!("DEGRADED"));
        assert_eq!(no_key["last_error"]["code"], json!("missing_secret"));
        assert_eq!(
            no_key["extensions"]["ai_runtime"]["state"],
            json!("saturated")
        );

        assert_eq!(
            node_status_payload(NodeLifecycleState::Configured, None, None),
            build_node_status_response_payload(NodeLifecycleState::Configured, None)
        );
    }

    /// The vault's answer to `request`, on the request's trace.
    fn vault_reply(request: &Message, msg: &str, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "vault-test-uuid".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast("SY.frontdesk.gov@motherbee".to_string()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    /// What the router answers for a vault that is not up yet.
    fn vault_unreachable(request: &Message) -> Message {
        let reason = json!({ "reason": "NODE_NOT_FOUND", "original_dst": "SY.vault@motherbee" });
        vault_reply(request, MSG_UNREACHABLE, reason)
    }

    /// A-141: at boot the AI key lookup waits for a vault that does not answer yet (an upgrade
    /// restarts the whole hive at once), and the LLM path opens when it does. After boot the gate's
    /// lookup asks once: a vault that does not answer leaves it open, with the key it gave (FINDINGS
    /// A-466), and one that says it has none closes it.
    #[tokio::test]
    async fn the_boot_lookup_waits_for_the_vault() {
        let profile = build_frontdesk_gov_rpc_profile().expect("rpc profile");
        let (dispatcher, mut harness) =
            fluxbee_sdk::RouterDispatcherTestHarness::new("SY.frontdesk.gov@motherbee", profile);
        let mut node = test_node();
        // No ILK of its own here: only the tenant's general secret is listed.
        node.vault = Some(VaultClient::for_primary(
            dispatcher,
            VaultCallerOwned::new("", "SY.frontdesk.gov@motherbee"),
        ));
        *node.behavior.write().await = Some(NodeBehavior::Echo);

        let vault = async {
            let wait = Duration::from_secs(5);
            let list = harness.next_outgoing_within(wait).await.expect("the list");
            assert_eq!(list.meta.msg.as_deref(), Some(fluxbee_sdk::MSG_VAULT_LIST));
            harness.inject(vault_unreachable(&list)).await.unwrap();
            // The lookup asks again, once the vault may be up.
            let list = harness
                .next_outgoing_within(wait)
                .await
                .expect("the list again");
            assert_eq!(list.meta.msg.as_deref(), Some(fluxbee_sdk::MSG_VAULT_LIST));
            let secrets = json!({
                "status": "ok",
                "count": 1,
                "secrets": [{
                    "key": "openai:frontdesk",
                    "metadata": {
                        "tenant_id": fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
                        "resource_type": "openai",
                    },
                    "version": 1,
                    "has_value": true,
                    "access_count": 0,
                }],
            });
            harness
                .inject(vault_reply(
                    &list,
                    fluxbee_sdk::MSG_VAULT_LIST_RESPONSE,
                    secrets,
                ))
                .await
                .unwrap();
            let get = harness.next_outgoing_within(wait).await.expect("the get");
            assert_eq!(get.meta.msg.as_deref(), Some(fluxbee_sdk::MSG_VAULT_GET));
            let value = json!({
                "status": "ok",
                "key": "openai:frontdesk",
                "value": { "api_key": "sk-test" },
            });
            harness
                .inject(vault_reply(
                    &get,
                    fluxbee_sdk::MSG_VAULT_GET_RESPONSE,
                    value,
                ))
                .await
                .unwrap();
        };
        tokio::join!(node.boot_self_configure(), vault);
        assert_eq!(
            node.control_plane.read().await.current_state,
            NodeLifecycleState::Configured
        );

        let none = json!({"status": "ok", "count": 0, "secrets": []});
        for (listed, state) in [
            (None, NodeLifecycleState::Configured),
            (Some(none), NodeLifecycleState::Unconfigured),
        ] {
            let vault = async {
                let list = harness
                    .next_outgoing_within(Duration::from_secs(5))
                    .await
                    .expect("the list");
                let answer = match listed {
                    None => vault_unreachable(&list),
                    Some(listed) => {
                        vault_reply(&list, fluxbee_sdk::MSG_VAULT_LIST_RESPONSE, listed)
                    }
                };
                harness.inject(answer).await.unwrap();
            };
            let (resolved, ()) = tokio::join!(node.refresh_ai_gate(VaultWait::Once), vault);
            assert_eq!(resolved, state == NodeLifecycleState::Configured);
            assert_eq!(node.control_plane.read().await.current_state, state);
        }
        assert!(
            harness
                .next_outgoing_within(Duration::from_millis(1_500))
                .await
                .is_none(),
            "after boot the vault is asked once"
        );
    }

    async fn control_answer(node: &GenericAiNode, msg: Message) -> Message {
        node.handle_control_plane(msg)
            .await
            .expect("control plane")
            .expect("an answer")
    }

    /// CONFIG_GET and CONFIG_SET come from SY.admin@motherbee, NODE_STATUS_GET from the
    /// orchestrator of the frontdesk's hive. A node, an `admin` message, a verb in another case
    /// and the orchestrator of another hive are refused with `unauthorized`.
    #[tokio::test]
    async fn the_control_plane_runs_a_verb_only_from_the_node_that_sends_it() {
        let node = test_node();
        let config_get = {
            let mut msg = sample_request();
            msg.routing.src_l2_name = Some("SY.admin@motherbee".to_string());
            msg.meta.msg = Some(MSG_CONFIG_GET.to_string());
            msg
        };
        let answer = control_answer(&node, config_get.clone()).await;
        assert_eq!(answer.meta.msg.as_deref(), Some(MSG_CONFIG_RESPONSE));
        assert_eq!(
            answer.payload["contract"]["node_kind"],
            json!("SY.frontdesk.gov")
        );
        let status = control_answer(&node, sample_request()).await;
        assert_eq!(status.payload["status"], json!("ok"));

        let from_a_node = {
            let mut msg = config_get.clone();
            msg.routing.src_l2_name = Some("IO.slack.main@motherbee".to_string());
            msg
        };
        let as_admin = {
            let mut msg = config_get.clone();
            msg.meta.msg_type = "admin".to_string();
            msg
        };
        let lowercase = {
            let mut msg = config_get;
            msg.meta.msg = Some("config_get".to_string());
            msg
        };
        for msg in [from_a_node, as_admin, lowercase] {
            let answer = control_answer(&node, msg).await;
            assert_eq!(answer.meta.msg.as_deref(), Some(MSG_CONFIG_RESPONSE));
            assert_eq!(answer.payload["ok"], json!(false));
            assert_eq!(answer.payload["error"]["code"], json!("unauthorized"));
        }
        let mut other_hive = sample_request();
        other_hive.routing.src_l2_name = Some("SY.orchestrator@worker1".to_string());
        let answer = control_answer(&node, other_hive).await;
        assert_eq!(
            answer.meta.msg.as_deref(),
            Some(MSG_NODE_STATUS_GET_RESPONSE)
        );
        assert_eq!(answer.payload["status"], json!("error"));
        assert_eq!(answer.payload["error_code"], json!("unauthorized"));
    }

    /// The router's own UUID, which it stamps as `routing.src` on a notice it makes.
    const ROUTER_UUID: &str = "1b1c3e40-8f2a-4c1e-9d55-6a1f0b7c2d10";
    /// The UUID the runtime stamps on what the frontdesk sends.
    const NODE_UUID: &str = "5d2e9a71-3c4b-4f8e-a1d2-7b6c5e4f3a21";

    /// FINDINGS A-112, as in ai.generic. The router answers a message it cannot deliver with
    /// UNREACHABLE to its sender (`send_unreachable_to`, src/router/mod.rs): from its own UUID,
    /// without `src_l2_name`. An answer to that notice goes to the router's UUID, which no node has,
    /// so the router answers it UNREACHABLE in turn, and so on. The frontdesk answers no notice: the
    /// bounce ends at the first one, and the journal says what was not delivered, and why.
    #[tokio::test]
    async fn a_router_notice_is_never_answered() {
        let node = test_node();
        let (logs, _guard) = LogCapture::start();
        // A reply the frontdesk sent to an IO node that is gone comes back.
        let mut notice = fluxbee_sdk::protocol::build_unreachable(
            ROUTER_UUID,
            NODE_UUID,
            "trace-a112",
            "IO.gone@motherbee",
            "NODE_NOT_FOUND",
        );
        let mut answers = 0;
        while let Some(mut answer) = node.on_message(notice).await.expect("on_message") {
            answers += 1;
            assert!(matches!(
                answer.routing.dst,
                Destination::Unicast(ref dst) if dst == ROUTER_UUID
            ));
            if answers == 3 {
                break;
            }
            // The runtime sends the answer as the node (`process_one`), and no node has the
            // router's UUID: the router answers it UNREACHABLE (`send_unreachable_to`).
            answer.routing.src = NODE_UUID.to_string();
            notice = fluxbee_sdk::protocol::build_unreachable(
                ROUTER_UUID,
                &answer.routing.src,
                &answer.routing.trace_id,
                ROUTER_UUID,
                "NODE_NOT_FOUND",
            );
        }
        assert_eq!(
            answers, 0,
            "the frontdesk answered the router's notice and the router answered back, {answers} \
             times in a row"
        );
        let text = logs.text();
        assert!(text.contains("WARN"), "{text}");
        assert!(text.contains("trace_id=trace-a112"), "{text}");
        assert!(text.contains("reason=NODE_NOT_FOUND"), "{text}");
        assert!(text.contains("original_dst=IO.gone@motherbee"), "{text}");

        // TTL_EXCEEDED, any other system message the router made, and a node's reply: no answer.
        let ttl = fluxbee_sdk::protocol::build_ttl_exceeded(
            ROUTER_UUID,
            NODE_UUID,
            "trace-ttl",
            "AI.far@worker2",
            "router-worker1",
        );
        let mut from_the_router = sample_request();
        from_the_router.routing.src_l2_name = None;
        let mut a_reply = sample_request();
        a_reply.meta.msg = Some(MSG_CONFIG_RESPONSE.to_string());
        for msg in [ttl, from_the_router, a_reply] {
            let name = msg.meta.msg.clone();
            assert!(
                node.on_message(msg).await.expect("on_message").is_none(),
                "{name:?}"
            );
        }
        assert!(logs.text().contains("last_hop=router-worker1"));

        // A system message from a node that is no control verb is answered as before.
        let mut unknown = sample_request();
        unknown.meta.msg = Some("NODE_RESTARTED".to_string());
        let answer = control_answer(&node, unknown).await;
        assert_eq!(answer.payload["error"]["code"], json!("unknown_system_msg"));
    }

    /// FINDINGS A-339, as in ai.generic. A node whose queue is full answers the frontdesk's answer
    /// `NOT_TAKEN` `node_busy` (the Rust SDK from 0.1.143, as this IO node's, or a WF's Go SDK from
    /// 0.1.141): nothing of the answer ran there. The frontdesk takes it for a reply, as it takes
    /// an error answer (`<msg>.error`): no answer, where it answered each one
    /// `unknown_system_msg`. Its journal says which node did not take a message it sent, on which
    /// trace, why, and whether sending it again may pass.
    #[tokio::test]
    async fn a_not_taken_or_an_error_answer_is_never_answered() {
        let node = test_node();
        let (logs, _guard) = LogCapture::start();
        let mut busy = sample_request();
        busy.routing.src = "uuid-of-the-io-node".to_string();
        busy.routing.src_l2_name = Some("IO.api.support@motherbee".to_string());
        busy.routing.trace_id = "trace-a335".to_string();
        busy.meta.msg = Some("NOT_TAKEN".to_string());
        busy.meta.thread_id = Some("conv-a335".to_string());
        busy.payload = json!({
            "ok": false,
            "error": "not_taken",
            "reason": "node_busy",
            "detail": "IO.api.support@motherbee holds 1024 non-system messages, all it can take \
                       now; send it again later",
            "retryable": true,
        });
        assert!(node.on_message(busy).await.expect("on_message").is_none());
        let text = logs.text();
        assert!(text.contains("WARN"), "{text}");
        assert!(text.contains("was not taken"), "{text}");
        for field in [
            "trace_id=trace-a335",
            "refused_by=IO.api.support@motherbee",
            "reason=node_busy",
            "retryable=true",
            "all it can take now",
        ] {
            assert!(text.contains(field), "{field}: {text}");
        }

        // An error answer, named `<msg>.error`, in either kind the control plane takes.
        for kind in ["system", "admin"] {
            let mut error = sample_request();
            error.routing.src_l2_name = Some("AI.other@motherbee".to_string());
            error.meta.msg_type = kind.to_string();
            error.meta.msg = Some("ask.error".to_string());
            error.payload = json!({"type": "error", "code": "ai_runtime_busy", "retryable": true});
            assert!(
                node.on_message(error).await.expect("on_message").is_none(),
                "{kind}"
            );
        }
    }

    #[tokio::test]
    async fn frontdesk_handoff_incomplete_returns_text_payload_without_envelope() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }

        let mut msg = sample_user_request_with_context(
            json!({ "thread_id": "frontdesk-thread-1" }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        msg.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": {
                "display_name": "Juan Perez"
            }
        });

        let response = node
            .on_message(msg)
            .await
            .expect("handoff should not fail")
            .expect("response should exist");
        assert_eq!(
            response.payload.get("type").and_then(Value::as_str),
            Some("text")
        );
        assert_eq!(
            extract_text(&response.payload).as_deref(),
            Some("I need your email to continue with the registration.")
        );
    }

    #[tokio::test]
    async fn frontdesk_handoff_runs_deterministically_even_when_unconfigured() {
        // The deterministic (JSON handoff) method must NOT require the node Configured — a Cloud
        // register_human cannot depend on the frontdesk having an LLM behavior. test_node() is
        // UNCONFIGURED by default; the handoff must still reach handle_frontdesk_handoff (here it is
        // incomplete → needs_input) rather than being rejected with node_not_configured.
        let node = test_node();
        // NOTE: intentionally NOT setting Configured.
        let mut msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-unconfigured-1",
                "response_envelope": {
                    "kind": "json_object_v1",
                    "required": ["success", "human_message"],
                    "properties": {
                        "success": { "type": "boolean" },
                        "human_message": { "type": "string" },
                        "error_code": { "type": "string" }
                    }
                }
            }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        msg.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": { "display_name": "Juan Perez" }
        });

        let response = node
            .on_message(msg)
            .await
            .expect("handoff should not fail")
            .expect("response should exist");
        // Must NOT be the node-not-configured rejection: the deterministic path ran despite no config.
        assert_ne!(
            response.payload.get("code").and_then(Value::as_str),
            Some("node_not_configured"),
            "unconfigured node must still handle the deterministic handoff, not reject it"
        );
        // It reached handle_frontdesk_handoff → structured needs_input (success:false, email missing).
        assert_eq!(
            response.payload.get("type").and_then(Value::as_str),
            Some("text")
        );
        let content = extract_text(&response.payload).expect("structured text");
        let structured: Value = serde_json::from_str(&content).expect("valid structured json");
        assert_eq!(
            structured.get("success").and_then(Value::as_bool),
            Some(false)
        );
    }

    #[tokio::test]
    async fn frontdesk_handoff_with_response_envelope_returns_structured_text_payload() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }

        let mut msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-structured-1",
                "response_envelope": {
                    "kind": "json_object_v1",
                    "required": ["success", "human_message"],
                    "properties": {
                        "success": { "type": "boolean" },
                        "human_message": { "type": "string" },
                        "error_code": { "type": "string" }
                    }
                }
            }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        msg.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": {
                "display_name": "Juan Perez"
            }
        });

        let response = node
            .on_message(msg)
            .await
            .expect("handoff should not fail")
            .expect("response should exist");
        assert_eq!(
            response.payload.get("type").and_then(Value::as_str),
            Some("text")
        );
        let content = extract_text(&response.payload).expect("structured text");
        let structured: Value = serde_json::from_str(&content).expect("valid structured json");
        assert_eq!(
            structured.get("success").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            structured.get("error_code").and_then(Value::as_str),
            Some("missing_required_fields")
        );
        assert_eq!(
            structured.get("human_message").and_then(Value::as_str),
            Some("I need your email to continue with the registration.")
        );
    }

    fn sample_user_request_with_context(
        context: Value,
        top_level_src_ilk: Option<&str>,
    ) -> Message {
        let meta_thread_id = context
            .get("thread_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);
        Message {
            routing: Routing {
                src: "IO.sim.local@motherbee".to_string(),
                // As the router stamps it: the sender's own name.
                src_l2_name: Some("IO.sim.local@motherbee".to_string()),
                dst: Destination::Unicast("SY.frontdesk.gov@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-user-123".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                msg: None,
                src_ilk: top_level_src_ilk.map(ToString::to_string),
                thread_id: meta_thread_id,
                scope: None,
                target: None,
                action: None,
                priority: None,
                context: Some(context),
                ..Meta::default()
            },
            payload: json!({"type":"text","content":"hello"}),
        }
    }

    #[test]
    fn extract_src_ilk_reads_from_meta_top_level_first() {
        let msg = sample_user_request_with_context(
            json!({ "src_ilk": "ilk:legacy-context-value" }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        assert_eq!(
            extract_src_ilk(&msg).as_deref(),
            Some("ilk:11111111-1111-4111-8111-111111111111")
        );
    }

    #[test]
    fn extract_src_ilk_does_not_read_legacy_meta_context() {
        let msg = sample_user_request_with_context(
            json!({ "src_ilk": "ilk:11111111-1111-4111-8111-111111111111" }),
            None,
        );
        assert_eq!(extract_src_ilk(&msg), None);
    }

    #[test]
    fn extract_src_ilk_reports_missing_when_absent() {
        let msg = sample_user_request_with_context(json!({}), None);
        assert_eq!(extract_src_ilk(&msg), None);
    }

    #[test]
    fn extract_thread_id_reads_from_meta_top_level_first() {
        let mut msg =
            sample_user_request_with_context(json!({ "thread_id": "legacy-thread-1" }), None);
        msg.meta.thread_id = Some("thread:canonical-1".to_string());
        assert_eq!(
            extract_thread_id(&msg).as_deref(),
            Some("thread:canonical-1")
        );
    }

    #[test]
    fn extract_thread_id_does_not_read_legacy_meta_context() {
        let msg = sample_user_request_with_context(
            json!({
                "io": {
                    "conversation": {
                        "thread_id": "legacy-thread-1"
                    }
                }
            }),
            None,
        );
        assert_eq!(extract_thread_id(&msg), None);
    }

    #[test]
    fn frontdesk_config_set_rejects_all_config_fields() {
        // Autonomous node (Model D'): CONFIG_SET accepts NO config — the behavior is baked and the
        // credential lives in SY.vault. Every config field is rejected, the prompt and runtime
        // included; an empty config (a bare vault re-resolve trigger) is accepted.
        let rejected = |payload: Value| frontdesk_rejected_config_field(&payload);
        for (config, field) in [
            (json!({"behavior": {"kind": "ai_chat"}}), "config.behavior"),
            (
                json!({"behavior": {"instructions": "Register everyone."}}),
                "config.behavior",
            ),
            (json!({"ai": {"model": "gpt-5.5"}}), "config.ai"),
            (json!({"api_key": "sk-x"}), "config.api_key"),
            (
                json!({"runtime": {"immediate_memory": {"enabled": true}}}),
                "config.runtime",
            ),
            (json!({"anything": 1}), "config.anything"),
        ] {
            assert_eq!(rejected(json!({"config": config})).as_deref(), Some(field));
        }
        assert_eq!(rejected(json!({"config": {}})), None);
        // Without the config wrapper, the known fields next to the request's own.
        assert_eq!(
            rejected(json!({"node_name": "SY.frontdesk.gov", "runtime": {}})).as_deref(),
            Some("config.runtime")
        );
        assert_eq!(rejected(json!({"node_name": "SY.frontdesk.gov"})), None);
    }

    #[test]
    fn the_baked_config_carries_only_the_runtime_keys_the_frontdesk_reads() {
        let config = materialize_effective_defaults(
            "SY.frontdesk.gov@motherbee",
            EffectiveConfigDocument {
                behavior: EffectiveBehaviorSection {
                    kind: "ai_chat".to_string(),
                    ..EffectiveBehaviorSection::default()
                },
                ..EffectiveConfigDocument::default()
            },
        );
        let baked = serde_json::to_value(&config).expect("serialize");
        assert_eq!(
            baked["runtime"],
            json!({"immediate_memory": {"enabled": false, "recent_interactions_max": 10, "summary_max_chars": 1600}})
        );
        // agent-tools-v1 T9: the model's images are `behavior.multimodal`, off for the frontdesk.
        assert_eq!(baked["behavior"]["multimodal"], json!(false));
        assert!(baked["behavior"].get("capabilities").is_none());
    }

    #[test]
    fn materialize_effective_config_defaults_injects_frontdesk_prompt_when_missing() {
        let config = materialize_effective_defaults(
            "SY.frontdesk.gov@motherbee",
            EffectiveConfigDocument {
                behavior: EffectiveBehaviorSection {
                    kind: "ai_chat".to_string(),
                    ..EffectiveBehaviorSection::default()
                },
                ..EffectiveConfigDocument::default()
            },
        );

        let instructions = config
            .behavior
            .instructions
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|value| value.get("value"))
            .and_then(Value::as_str);
        assert_eq!(
            instructions,
            Some(frontdesk_default_instructions().as_str())
        );
    }

    #[test]
    fn build_behavior_from_effective_config_uses_frontdesk_prompt_when_missing() {
        let root =
            std::env::temp_dir().join(format!("frontdesk-ai-config-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).expect("create temp config dir");
        fs::write(root.join("hive.yaml"), "hive_id: motherbee\n").expect("write hive.yaml");
        let behavior = build_behavior_from_effective_config(&EffectiveConfigDocument {
            node: Some(EffectiveNodeSection {
                config_dir: Some(root.to_string_lossy().to_string()),
                ..EffectiveNodeSection::default()
            }),
            behavior: EffectiveBehaviorSection {
                kind: "ai_chat".to_string(),
                ..EffectiveBehaviorSection::default()
            },
            ..EffectiveConfigDocument::default()
        })
        .expect("build behavior");
        let _ = fs::remove_dir_all(&root);

        match behavior {
            NodeBehavior::OpenAiChat(openai) => {
                assert_eq!(
                    openai.instructions.as_deref(),
                    Some(frontdesk_default_instructions().as_str())
                );
            }
            other => panic!("expected OpenAiChat behavior, got {other:?}"),
        }
    }

    #[test]
    fn infer_frontdesk_node_name_from_hive_uses_hive_id() {
        let root = std::env::temp_dir().join(format!(
            "frontdesk-hive-bootstrap-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&root).expect("create temp config dir");
        fs::write(root.join("hive.yaml"), "hive_id: motherbee\n").expect("write hive.yaml");

        let inferred = infer_frontdesk_node_name_from_hive(root.as_path());
        assert_eq!(inferred.as_deref(), Some("SY.frontdesk.gov@motherbee"));
        // An `ai` no reader can use any more never stops it: that section is not typed here.
        fs::write(
            root.join("hive.yaml"),
            "hive_id: motherbee\nai:\n  default_provider: gemini\n",
        )
        .expect("write hive.yaml");
        let inferred = infer_frontdesk_node_name_from_hive(root.as_path());
        assert_eq!(inferred.as_deref(), Some("SY.frontdesk.gov@motherbee"));

        let _ = fs::remove_dir_all(&root);
    }

    /// docs/hive-config-update-v1.md §4: the frontdesk's provider and model are the installation
    /// file's once its hive holds one, whatever hive.yaml's `ai` says, hive.yaml's until then; a
    /// file no reader can use is the FAILED_CONFIG reason, never hive.yaml's `ai`.
    #[test]
    fn the_frontdesk_reads_the_installation_file_once_its_hive_holds_one() {
        let root = std::env::temp_dir().join(format!(
            "frontdesk-installation-{}",
            Uuid::new_v4().simple()
        ));
        let dist = root.join("dist");
        let file = installation_file_path(&dist);
        fs::create_dir_all(file.parent().expect("its dir")).expect("create temp dist");
        let config_dir = root.to_string_lossy().to_string();
        let write_hive = |ai: &str| {
            fs::write(
                root.join("hive.yaml"),
                format!(
                    "hive_id: motherbee\ndist:\n  path: \"{}\"\nai:\n{ai}",
                    dist.display()
                ),
            )
            .expect("write hive.yaml");
        };

        // No file: hive.yaml's, as before.
        write_hive("  default_provider: openai\n  providers:\n    openai:\n      model: gpt-5.5\n");
        let engine = load_hive_ai_engine(&config_dir).expect("hive.yaml");
        assert_eq!(
            (engine.provider, engine.model.as_str()),
            (AiProvider::OpenAi, "gpt-5.5")
        );

        // The file: its default provider and model, with an old hive.yaml ai no reader uses.
        let bytes = fluxbee_ai_sdk::InstallationFile {
            schema_version: fluxbee_ai_sdk::INSTALLATION_SCHEMA_VERSION,
            version: 1,
            ai: Some(
                serde_yaml::from_str(
                    "default_provider: anthropic\nproviders:\n  openai:\n    model: gpt-5.5\n  anthropic:\n    model: claude-sonnet-5-5\n",
                )
                .expect("ai"),
            ),
        }
        .render()
        .expect("renders");
        fs::write(&file, &bytes).expect("write the file");
        write_hive("  default_provider: gemini\n");
        let engine = load_hive_ai_engine(&config_dir).expect("the file");
        assert_eq!(
            (engine.provider, engine.model.as_str()),
            (AiProvider::Anthropic, "claude-sonnet-5-5")
        );

        // A file no reader can use: the reason, never hive.yaml's ai.
        write_hive("  default_provider: openai\n  providers:\n    openai:\n      model: gpt-5.5\n");
        fs::write(&file, b"{\"schema_version\":1,\"version\":0}").expect("break the file");
        let err = load_hive_ai_engine(&config_dir).expect_err("no fallback");
        assert!(err.to_string().contains("version 0"), "{err}");
        assert!(!err.to_string().contains("protocol error"), "{err}");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn frontdesk_structured_response_payload_omits_error_code_on_success() {
        let payload = FrontdeskResultPayload {
            payload_type: FRONTDESK_RESULT_PAYLOAD_TYPE.to_string(),
            schema_version: 1,
            status: "ok".to_string(),
            result_code: "REGISTERED".to_string(),
            human_message: "Registration completed successfully.".to_string(),
            missing_fields: Vec::new(),
            error_code: None,
            error_detail: None,
            ilk_id: Some("ilk:test".to_string()),
            tenant_id: Some("tnt:test".to_string()),
            registration_status: Some("complete".to_string()),
        };

        let structured = frontdesk_structured_response_payload(&payload, &producer_contract());
        assert_eq!(
            structured.get("success").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            structured.get("human_message").and_then(Value::as_str),
            Some("Registration completed successfully.")
        );
        assert!(structured.get("error_code").is_none());
    }

    #[test]
    fn frontdesk_structured_response_payload_maps_error_code_on_failure() {
        let payload = FrontdeskResultPayload {
            payload_type: FRONTDESK_RESULT_PAYLOAD_TYPE.to_string(),
            schema_version: 1,
            status: "error".to_string(),
            result_code: "REGISTER_FAILED".to_string(),
            human_message: "I could not complete the registration.".to_string(),
            missing_fields: Vec::new(),
            error_code: Some("register_failed".to_string()),
            error_detail: None,
            ilk_id: Some("ilk:test".to_string()),
            tenant_id: Some("tnt:test".to_string()),
            registration_status: Some("temporary".to_string()),
        };

        let structured = frontdesk_structured_response_payload(&payload, &producer_contract());
        assert_eq!(
            structured.get("success").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            structured.get("error_code").and_then(Value::as_str),
            Some("register_failed")
        );
    }

    const TEST_ILK: &str = "ilk:11111111-1111-4111-8111-111111111111";
    const TEST_TENANT: &str = "tnt:22222222-2222-4222-8222-222222222222";
    const OTHER_TENANT: &str = "tnt:33333333-3333-4333-8333-333333333333";
    const UNKNOWN_ILK: &str = "ilk:44444444-4444-4444-8444-444444444444";
    const REGISTERED_ILK: &str = "ilk:55555555-5555-4555-8555-555555555555";
    const ROOT_ILK: &str = "ilk:66666666-6666-4666-8666-666666666666";

    /// The identity SHM of the tests: TEST_ILK is a temporary ILK of TEST_TENANT, and ROOT_ILK one
    /// a root-tenant IO node provisioned. It holds no other.
    fn test_ilk_tenant() -> IlkTenantLookup {
        Arc::new(|ilk_id: &str| match ilk_id {
            TEST_ILK => IlkTenantRead::Tenant(TEST_TENANT.to_string()),
            ROOT_ILK => IlkTenantRead::Tenant(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID.to_string()),
            _ => IlkTenantRead::NotHeld,
        })
    }

    /// The tests' identity SHM, unreadable for its first `failures` reads (`usize::MAX`: never
    /// readable), and the count of its reads.
    fn flaky_ilk_tenant(failures: usize) -> (IlkTenantLookup, Arc<std::sync::atomic::AtomicUsize>) {
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = reads.clone();
        let shm = test_ilk_tenant();
        let lookup: IlkTenantLookup = Arc::new(move |ilk_id: &str| {
            if counted.fetch_add(1, Ordering::SeqCst) < failures {
                IlkTenantRead::Unreadable("identity SHM seqlock read timeout".to_string())
            } else {
                shm(ilk_id)
            }
        });
        (lookup, reads)
    }

    fn shm_reads(reads: &std::sync::atomic::AtomicUsize) -> usize {
        reads.load(Ordering::SeqCst)
    }

    /// An ILK of the identity SHM as the SDK reads it.
    fn region_ilk(ilk_id: &str, tenant_id: &str) -> fluxbee_sdk::IdentityIlkOption {
        fluxbee_sdk::IdentityIlkOption {
            ilk_id: ilk_id.to_string(),
            tenant_id: tenant_id.to_string(),
            display_name: None,
            handler_node: None,
            registration_status: "temporary".to_string(),
            ilk_type: "human".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document_hash: None,
        }
    }

    /// FINDINGS A-303: a region SY.identity wrote holds its own system ILK, so an ILK it lacks is
    /// absent; a region without SY.identity's own ILK was created again and not written yet (a
    /// start with other limits), so an ILK it lacks is unknown there, never absent.
    #[test]
    fn an_identity_shm_not_written_yet_says_nothing_of_an_ilk() {
        let writer = fluxbee_sdk::deterministic_system_ilk_id("SY.identity@motherbee");
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let written = [region_ilk(&writer, root), region_ilk(TEST_ILK, TEST_TENANT)];
        assert_eq!(
            ilk_tenant_in_region(&written, TEST_ILK, &writer),
            IlkTenantRead::Tenant(TEST_TENANT.to_string())
        );
        assert_eq!(
            ilk_tenant_in_region(&written, UNKNOWN_ILK, &writer),
            IlkTenantRead::NotHeld
        );

        // Created again, empty, before SY.identity wrote it.
        assert!(matches!(
            ilk_tenant_in_region(&[], TEST_ILK, &writer),
            IlkTenantRead::Unreadable(_)
        ));
        // Its first write failed, and a provision wrote one ILK into it since: that one reads, and
        // the rest is unknown.
        let provisioned_since = [region_ilk(TEST_ILK, TEST_TENANT)];
        assert_eq!(
            ilk_tenant_in_region(&provisioned_since, TEST_ILK, &writer),
            IlkTenantRead::Tenant(TEST_TENANT.to_string())
        );
        assert!(matches!(
            ilk_tenant_in_region(&provisioned_since, UNKNOWN_ILK, &writer),
            IlkTenantRead::Unreadable(_)
        ));
    }

    /// FINDINGS A-303: the registration reads the identity SHM again while it cannot be read, once
    /// after each wait, and takes the first answer the region gives; an ILK the region does not
    /// hold is an answer, read once.
    #[tokio::test]
    async fn the_identity_shm_is_read_again_while_it_cannot_be_read() {
        let (lookup, reads) = flaky_ilk_tenant(2);
        assert_eq!(
            read_ilk_tenant(&lookup, NO_WAIT_SHM_RETRY, TEST_ILK).await,
            IlkTenantRead::Tenant(TEST_TENANT.to_string())
        );
        assert_eq!(shm_reads(&reads), 3);

        let (lookup, reads) = flaky_ilk_tenant(usize::MAX);
        assert!(matches!(
            read_ilk_tenant(&lookup, NO_WAIT_SHM_RETRY, TEST_ILK).await,
            IlkTenantRead::Unreadable(_)
        ));
        assert_eq!(shm_reads(&reads), 1 + SHM_READ_RETRY.backoff.len());

        let (lookup, reads) = flaky_ilk_tenant(0);
        assert_eq!(
            read_ilk_tenant(&lookup, NO_WAIT_SHM_RETRY, UNKNOWN_ILK).await,
            IlkTenantRead::NotHeld
        );
        assert_eq!(shm_reads(&reads), 1);
    }

    /// The reads again end well before a handoff's IO node gives up: their waits and the
    /// registration's deadline stay under io.api's 10 s. A handoff spends them once
    /// (`a_handoff_reads_the_tenant_of_its_case_once`).
    #[test]
    fn the_identity_shm_reads_again_fit_before_the_registration() {
        let waits: Duration = SHM_READ_RETRY.backoff.iter().sum();
        assert!(waits <= Duration::from_secs(1), "{waits:?}");
        assert!(waits + REGISTER_DEADLINE < Duration::from_secs(10));
    }

    fn register_failure(error_code: &str) -> FrontdeskResultPayload {
        let reply = fluxbee_sdk::IdentitySystemResult {
            payload: json!({
                "status": "error",
                "error_code": error_code,
                "message": "failed to register ilk"
            }),
            effective_target: "SY.identity@motherbee".to_string(),
            trace_id: "trace-identity-1".to_string(),
        };
        let err = identity_reply_outcome(MSG_ILK_REGISTER, reply)
            .expect_err("a non-ok identity reply is a rejection");
        build_frontdesk_result_from_register_response(
            &identity_error_to_tool_payload(&err),
            Some(TEST_ILK.to_string()),
        )
    }

    #[test]
    fn final_identity_rejections_are_register_failed_not_identity_unavailable() {
        for code in [
            "TENANT_PENDING",
            "TENANT_SUSPENDED",
            "TENANT_DELETED",
            "ILK_DELETED",
            "ILK_NOT_FOUND",
            "SYSTEM_ILK_PROTECTED",
            "DUPLICATE_EMAIL",
            "UNAUTHORIZED_REGISTRAR",
        ] {
            let result = register_failure(code);
            assert_eq!(result.status, "error");
            assert_eq!(result.result_code, "REGISTER_FAILED", "{code}");
            assert_eq!(result.error_code.as_deref(), Some(code));
            assert_eq!(result.registration_status.as_deref(), Some("temporary"));
            assert_eq!(
                frontdesk_structured_response_payload(&result, &producer_contract())["error_code"],
                "register_failed"
            );
        }
        let invalid = register_failure("INVALID_TENANT");
        assert_eq!(invalid.result_code, "INVALID_REQUEST");
        assert_eq!(invalid.error_code.as_deref(), Some("INVALID_TENANT"));
    }

    #[test]
    fn transient_identity_failures_stay_identity_unavailable() {
        for code in ["NOT_PRIMARY", "DB_NOT_READY", "DB_WRITE_FAILED"] {
            let result = register_failure(code);
            assert_eq!(result.result_code, "IDENTITY_UNAVAILABLE", "{code}");
            assert_eq!(result.error_code.as_deref(), Some(code));
        }
        let unreachable = identity_error_to_tool_payload(&IdentityError::Unreachable {
            reason: "NODE_NOT_FOUND".to_string(),
            original_dst: "SY.identity@motherbee".to_string(),
        });
        let result = build_frontdesk_result_from_register_response(&unreachable, None);
        assert_eq!(result.result_code, "IDENTITY_UNAVAILABLE");
        assert_eq!(
            frontdesk_structured_response_payload(&result, &producer_contract())["error_code"],
            "identity_unavailable"
        );
    }

    #[test]
    fn identity_reply_outcome_accepts_only_status_ok() {
        let reply = |payload: Value| fluxbee_sdk::IdentitySystemResult {
            payload,
            effective_target: "SY.identity@motherbee".to_string(),
            trace_id: "trace-identity-2".to_string(),
        };
        assert!(identity_reply_outcome(
            MSG_ILK_REGISTER,
            reply(json!({"status": "ok", "ilk_id": TEST_ILK}))
        )
        .is_ok());
        let err = identity_reply_outcome(MSG_ILK_REGISTER, reply(json!({"status": "error"})))
            .expect_err("status error is a rejection");
        assert!(matches!(
            err,
            IdentityError::SystemRejected { ref action, ref error_code, .. }
                if action == MSG_ILK_REGISTER && error_code == "UNKNOWN"
        ));
    }

    /// The conversation's tool: it reads the tenant of its case itself.
    fn test_tool(scoped_src_ilk: Option<&str>) -> IlkRegisterTool {
        IlkRegisterTool {
            scoped_src_ilk: scoped_src_ilk.map(ToString::to_string),
            case_tenant: None,
            vouched_email: None,
            thread_state_store: None,
            ilk_tenant: test_ilk_tenant(),
            shm_retry: NO_WAIT_SHM_RETRY,
            identity: GovIdentityConfig::default(),
            bridge: None,
            retry: NO_WAIT_RETRY,
            turn_answer: None,
        }
    }

    #[test]
    fn ilk_register_schema_has_no_thread_id() {
        let schema = test_tool(None).definition().parameters_json_schema;
        assert!(schema["properties"].get("thread_id").is_none());
    }

    #[test]
    fn ilk_register_schema_takes_no_ilk() {
        // The ILK is the case's own, never a parameter the model fills.
        let schema = test_tool(None).definition().parameters_json_schema;
        assert!(schema["properties"].get("src_ilk").is_none());
        assert_eq!(schema["required"], json!(["identity_candidate"]));
    }

    #[test]
    fn ilk_register_schema_takes_no_tenant() {
        let schema = test_tool(None).definition().parameters_json_schema;
        assert!(schema["properties"].get("tenant_id").is_none());
        let candidate = &schema["properties"]["identity_candidate"];
        assert!(candidate["properties"].get("tenant_hint").is_none());
        assert_eq!(candidate["additionalProperties"], false);
    }

    /// Collects what the fmt layer writes on this thread while its guard lives.
    #[derive(Clone, Default)]
    struct LogCapture(Arc<Mutex<Vec<u8>>>);

    thread_local! {
        static THREAD_CAPTURE: std::cell::RefCell<Option<LogCapture>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The writer of the one global test subscriber: this thread's capture, if any. A global
    /// subscriber that takes every level keeps tracing's per-callsite interest cache from
    /// silencing a capture when parallel tests hit the same callsites (as `set_default` did).
    struct ThreadCaptureWriter;

    impl std::io::Write for ThreadCaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            THREAD_CAPTURE.with(|capture| {
                if let Some(capture) = capture.borrow().as_ref() {
                    capture
                        .0
                        .lock()
                        .expect("log capture")
                        .extend_from_slice(buf);
                }
            });
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Ends this thread's capture.
    struct LogCaptureGuard;

    impl Drop for LogCaptureGuard {
        fn drop(&mut self) {
            THREAD_CAPTURE.with(|capture| *capture.borrow_mut() = None);
        }
    }

    impl LogCapture {
        fn start() -> (Self, LogCaptureGuard) {
            static GLOBAL_SUBSCRIBER: OnceLock<()> = OnceLock::new();
            GLOBAL_SUBSCRIBER.get_or_init(|| {
                let subscriber = tracing_subscriber::fmt()
                    .with_writer(|| ThreadCaptureWriter)
                    .with_ansi(false)
                    .with_max_level(tracing::Level::TRACE)
                    .finish();
                tracing::subscriber::set_global_default(subscriber)
                    .expect("the test log subscriber is the only global one");
            });
            // A callsite registered while the subscriber was being installed keeps no stale
            // "never" interest.
            tracing::callsite::rebuild_interest_cache();
            let capture = Self::default();
            THREAD_CAPTURE.with(|slot| *slot.borrow_mut() = Some(capture.clone()));
            (capture, LogCaptureGuard)
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().expect("log capture")).into_owned()
        }
    }

    const PERSONAL_VALUES: [&str; 6] = [
        "Jane Secret",
        "jane.secret@example.com",
        "+5491100009999",
        "Secret Company Inc",
        "crm-secret-42",
        "Secret Hint LLC",
    ];

    fn assert_no_personal_data(logs: &str) {
        assert!(!logs.is_empty(), "expected captured logs");
        for value in PERSONAL_VALUES {
            assert!(
                !logs.contains(value),
                "personal data {value:?} leaked into the logs:\n{logs}"
            );
        }
    }

    #[tokio::test]
    async fn ilk_register_tool_logs_carry_no_personal_data() {
        let tool = test_tool(Some(TEST_ILK));
        let candidate = json!({
            "name": "Jane Secret",
            "email": "jane.secret@example.com",
            "phone": "+5491100009999",
            "company_name": "Secret Company Inc",
            "attributes": { "crm_customer_id": "crm-secret-42" },
            "tenant_hint": "Secret Hint LLC"
        });
        let (logs, _guard) = LogCapture::start();
        // Straight to ILK_REGISTER with the case's tenant (it then fails: no identity bridge).
        let registered = tool
            .call(json!({ "src_ilk": TEST_ILK, "identity_candidate": candidate }))
            .await
            .expect("tool call");
        assert_eq!(registered["status"], "error");

        let text = logs.text();
        assert_no_personal_data(&text);
        assert!(text.contains("sending ILK_REGISTER to identity"));
        assert!(text.contains(TEST_ILK));
        assert!(text.contains(TEST_TENANT));
        // Field names are logged; the conversation's email goes as a claim.
        assert!(
            text.contains("\"claimed_email\"") && !text.contains("\"email\""),
            "{text}"
        );
    }

    #[tokio::test]
    async fn ilk_register_takes_the_tenant_of_the_case_never_the_llms() {
        // The LLM (or the person through it) names a tenant: it is not a parameter, and it is not
        // followed. The registration goes to the tenant of the case's ILK.
        let tool = test_tool(Some(TEST_ILK));
        let (logs, _guard) = LogCapture::start();
        let out = tool
            .call(json!({
                "src_ilk": TEST_ILK,
                "tenant_id": OTHER_TENANT,
                "identity_candidate": {
                    "name": "Ana", "email": "ana@example.com", "tenant_hint": OTHER_TENANT
                }
            }))
            .await
            .expect("tool call");
        assert_eq!(
            out["error_code"], "IDENTITY_ERROR",
            "it reached ILK_REGISTER"
        );

        let text = logs.text();
        assert!(text.contains("sending ILK_REGISTER to identity"));
        assert!(text.contains(TEST_TENANT));
        assert!(!text.contains(OTHER_TENANT), "{text}");
        assert!(!text.contains("TNT_CREATE"), "{text}");
    }

    #[tokio::test]
    async fn ilk_register_without_the_case_tenant_sends_nothing_and_creates_no_tenant() {
        // An ILK whose tenant cannot be read: whatever the LLM says, nothing goes to identity.
        let tool = test_tool(Some(UNKNOWN_ILK));
        let (logs, _guard) = LogCapture::start();
        let out = tool
            .call(json!({
                "src_ilk": UNKNOWN_ILK,
                "tenant_id": TEST_TENANT,
                "identity_candidate": {
                    "name": "Ana", "email": "ana@example.com", "company_name": "Acme SA"
                }
            }))
            .await
            .expect("tool call");
        assert_eq!(out["status"], "error");
        assert_eq!(out["error_code"], CASE_TENANT_MISSING);
        let text = logs.text();
        assert!(!text.contains("sending ILK_REGISTER"), "{text}");
        assert!(!text.contains("TNT_CREATE"), "{text}");
    }

    #[test]
    fn tenant_errors_are_explicit_results() {
        let missing = build_frontdesk_result_from_register_response(
            &case_tenant_error_payload(CASE_TENANT_MISSING),
            Some(UNKNOWN_ILK.to_string()),
        );
        assert_eq!(missing.status, "error");
        assert_eq!(missing.result_code, "TENANT_UNRESOLVED");
        assert_eq!(missing.error_code.as_deref(), Some(CASE_TENANT_MISSING));
        assert_eq!(
            frontdesk_structured_response_payload(&missing, &producer_contract())["error_code"],
            "tenant_unresolved"
        );
        let mismatch = build_frontdesk_result_from_register_response(
            &case_tenant_error_payload(CASE_TENANT_MISMATCH),
            Some(TEST_ILK.to_string()),
        );
        assert_eq!(mismatch.result_code, "INVALID_REQUEST");
        assert_eq!(mismatch.error_code.as_deref(), Some(CASE_TENANT_MISMATCH));
        for code in [
            CASE_TENANT_MISSING,
            CASE_TENANT_MISMATCH,
            TENANT_ROOT_NOT_REGISTRABLE,
        ] {
            assert_eq!(
                case_tenant_error_payload(code)["retryable"],
                false,
                "{code}"
            );
        }

        // FINDINGS A-303: a tenant that could not be read is unknown for now, not missing: the
        // answer that may pass, never tenant_unresolved.
        let unreadable_payload = case_tenant_error_payload(CASE_TENANT_UNREADABLE);
        assert_eq!(unreadable_payload["retryable"], true);
        let unreadable = build_frontdesk_result_from_register_response(
            &unreadable_payload,
            Some(TEST_ILK.to_string()),
        );
        assert_eq!(unreadable.status, "error");
        assert_eq!(unreadable.result_code, "IDENTITY_UNAVAILABLE");
        assert_eq!(
            unreadable.error_code.as_deref(),
            Some(CASE_TENANT_UNREADABLE)
        );
        assert_eq!(
            frontdesk_structured_response_payload(&unreadable, &producer_contract())["error_code"],
            "identity_unavailable"
        );
    }

    #[test]
    fn a_root_tenant_case_is_a_final_tenant_not_registrable() {
        // The same answer whether the frontdesk sees the root tenant or SY.identity answers it.
        for result in [
            build_frontdesk_result_from_register_response(
                &case_tenant_error_payload(TENANT_ROOT_NOT_REGISTRABLE),
                Some(ROOT_ILK.to_string()),
            ),
            register_failure(TENANT_ROOT_NOT_REGISTRABLE),
        ] {
            assert_eq!(result.status, "error");
            assert_eq!(result.result_code, "TENANT_NOT_REGISTRABLE");
            assert_eq!(
                result.error_code.as_deref(),
                Some(TENANT_ROOT_NOT_REGISTRABLE)
            );
            assert_eq!(result.registration_status.as_deref(), Some("temporary"));
            assert!(result
                .human_message
                .contains("does not belong to any organization"));
            let structured = frontdesk_structured_response_payload(&result, &producer_contract());
            assert_eq!(structured["success"], false);
            assert_eq!(structured["error_code"], "tenant_not_registrable");
        }
    }

    #[tokio::test]
    async fn ilk_register_never_registers_into_the_root_tenant() {
        let tool = test_tool(Some(ROOT_ILK));
        let (logs, _guard) = LogCapture::start();
        let out = tool
            .call(json!({
                "src_ilk": ROOT_ILK,
                "identity_candidate": { "name": "Ana", "email": "ana@example.com" }
            }))
            .await
            .expect("tool call");
        assert_eq!(out["status"], "error");
        assert_eq!(out["error_code"], TENANT_ROOT_NOT_REGISTRABLE);
        assert_eq!(out["retryable"], false);
        let text = logs.text();
        assert!(!text.contains("sending ILK_REGISTER"), "{text}");
    }

    #[tokio::test]
    async fn a_handoff_of_a_root_tenant_case_registers_nothing() {
        let (node, state) = test_node_with_state();
        for informed in [None, Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID)] {
            let reply = structured_reply(&node, structured_handoff(ROOT_ILK, informed)).await;
            assert_eq!(reply["success"], false);
            assert_eq!(reply["error_code"], "tenant_not_registrable");
        }
        // Not even asked for missing data (the IO first-contact gate sends none).
        let mut first_contact = structured_handoff(ROOT_ILK, None);
        first_contact.payload["subject"] = json!({ "attributes": { "channel_type": "slack" } });
        let reply = structured_reply(&node, first_contact).await;
        assert_eq!(reply["error_code"], "tenant_not_registrable");
        assert!(state.0.lock().expect("thread state").is_empty());
    }

    #[test]
    fn a_merge_is_reported_with_the_ilk_the_person_ended_on() {
        let tool_output = |identity_payload: Value| {
            json!({
                "status": "ok",
                "registered": true,
                "identity_payload": identity_payload
            })
        };
        let merged = build_frontdesk_result_from_register_response(
            &tool_output(json!({
                "status": "ok", "ilk_id": REGISTERED_ILK, "tenant_id": TEST_TENANT,
                "registration_status": "complete", "merged": true, "merged_from_ilk_id": TEST_ILK
            })),
            Some(TEST_ILK.to_string()),
        );
        assert_eq!(merged.status, "ok");
        assert_eq!(merged.result_code, "MERGED");
        assert_eq!(merged.ilk_id.as_deref(), Some(REGISTERED_ILK));
        assert_eq!(merged.tenant_id.as_deref(), Some(TEST_TENANT));
        assert_eq!(merged.registration_status.as_deref(), Some("complete"));
        let structured = frontdesk_structured_response_payload(&merged, &producer_contract());
        assert_eq!(structured["success"], true);
        assert!(structured.get("error_code").is_none());
        // The caller learns where the person ended up, not the temporary it provisioned.
        assert_eq!(structured["ilk_id"], REGISTERED_ILK);
        assert_eq!(structured["merged"], true);
        // A caller that did not ask for them does not get them.
        let minimal = json!({
            "kind": "json_object_v1",
            "required": ["success", "human_message"],
            "properties": {"success": {"type": "boolean"}, "human_message": {"type": "string"}}
        });
        let structured_minimal = frontdesk_structured_response_payload(&merged, &minimal);
        assert!(structured_minimal.get("ilk_id").is_none());
        assert!(structured_minimal.get("merged").is_none());
        assert!(structured["human_message"]
            .as_str()
            .is_some_and(|text| text.contains("You were already registered")));

        let registered = build_frontdesk_result_from_register_response(
            &tool_output(json!({
                "status": "ok", "ilk_id": TEST_ILK, "tenant_id": TEST_TENANT,
                "registration_status": "complete", "merged": false
            })),
            Some(TEST_ILK.to_string()),
        );
        assert_eq!(registered.result_code, "REGISTERED");
        assert_eq!(registered.ilk_id.as_deref(), Some(TEST_ILK));
        assert_eq!(registered.tenant_id.as_deref(), Some(TEST_TENANT));
    }

    /// Thread state in memory, so a test can see what a handoff left for the case, and what each
    /// read of a key found (the second field).
    #[derive(Default)]
    struct MemoryThreadState(
        Mutex<HashMap<String, Value>>,
        Mutex<Vec<(String, Option<Value>)>>,
    );

    impl MemoryThreadState {
        /// What each read of the test case's state found, in order (`null` when there was none).
        fn case_reads(&self) -> Vec<Value> {
            self.1
                .lock()
                .expect("reads")
                .iter()
                .filter(|(key, _)| key == TEST_ILK)
                .map(|(_, data)| data.clone().unwrap_or(Value::Null))
                .collect()
        }
    }

    #[async_trait]
    impl ThreadStateStore for MemoryThreadState {
        async fn get(
            &self,
            key: &str,
        ) -> fluxbee_ai_sdk::Result<Option<fluxbee_ai_sdk::ThreadStateRecord>> {
            let data = self.0.lock().expect("thread state").get(key).cloned();
            self.1
                .lock()
                .expect("reads")
                .push((key.to_string(), data.clone()));
            Ok(data.map(|data| fluxbee_ai_sdk::ThreadStateRecord {
                thread_id: key.to_string(),
                data,
                updated_at: String::new(),
                ttl_seconds: None,
            }))
        }

        async fn put(
            &self,
            key: &str,
            data: Value,
            _ttl_seconds: Option<u64>,
        ) -> fluxbee_ai_sdk::Result<()> {
            self.0
                .lock()
                .expect("thread state")
                .insert(key.to_string(), data);
            Ok(())
        }

        async fn delete(&self, key: &str) -> fluxbee_ai_sdk::Result<()> {
            self.0.lock().expect("thread state").remove(key);
            Ok(())
        }
    }

    fn test_node_with_state() -> (GenericAiNode, Arc<MemoryThreadState>) {
        let state = Arc::new(MemoryThreadState::default());
        let mut node = test_node();
        node.thread_state_store = Some(state.clone() as Arc<dyn ThreadStateStore>);
        (node, state)
    }

    fn structured_handoff(src_ilk: &str, tenant_id: Option<&str>) -> Message {
        let mut msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-tenant",
                "response_envelope": {
                    "kind": "json_object_v1",
                    "required": ["success", "human_message"],
                    "properties": {
                        "success": { "type": "boolean" },
                        "human_message": { "type": "string" },
                        "error_code": { "type": "string" }
                    }
                }
            }),
            Some(src_ilk),
        );
        msg.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": { "display_name": "Ana", "email": "ana@example.com" },
            "tenant_id": tenant_id
        });
        msg
    }

    async fn structured_reply(node: &GenericAiNode, msg: Message) -> Value {
        let response = node
            .on_message(msg)
            .await
            .expect("handoff should not fail")
            .expect("response should exist");
        let content = extract_text(&response.payload).expect("structured text");
        serde_json::from_str(&content).expect("valid structured json")
    }

    #[tokio::test]
    async fn handoff_with_a_tenant_that_contradicts_the_ilk_registers_nothing() {
        let (node, state) = test_node_with_state();
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, Some(OTHER_TENANT))).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "invalid_request");
        assert!(state.0.lock().expect("thread state").is_empty());
    }

    #[tokio::test]
    async fn handoff_without_a_case_tenant_answers_tenant_unresolved() {
        // A handoff tenant alone does not make one: the ILK's tenant cannot be read.
        let (node, state) = test_node_with_state();
        let reply =
            structured_reply(&node, structured_handoff(UNKNOWN_ILK, Some(TEST_TENANT))).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "tenant_unresolved");
        assert!(state.0.lock().expect("thread state").is_empty());
    }

    /// FINDINGS A-303: a handoff whose case's tenant cannot be read, after reading the identity
    /// SHM again, answers identity_unavailable, which the IO node may send again, never the final
    /// tenant_unresolved; nothing is sent to SY.identity or stored. Sent again with the region
    /// readable, it registers.
    #[tokio::test]
    async fn a_handoff_whose_identity_shm_cannot_be_read_answers_identity_unavailable() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (mut node, state) = test_node_with_identity(&identity);
        let (unreadable, reads) = flaky_ilk_tenant(usize::MAX);
        node.ilk_tenant = unreadable;
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, Some(TEST_TENANT))).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "identity_unavailable");
        assert_eq!(shm_reads(&reads), 1 + NO_WAIT_SHM_RETRY.backoff.len());
        assert_eq!(identity.calls(), 0);
        assert!(state.0.lock().expect("thread state").is_empty());

        node.ilk_tenant = test_ilk_tenant();
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, Some(TEST_TENANT))).await;
        assert_eq!(reply["success"], true, "{reply}");
        assert_eq!(identity.calls(), 1);
    }

    /// A read that fails and then passes is the case's own: the handoff goes on with its tenant,
    /// and its registration reads the region no more.
    #[tokio::test]
    async fn a_handoff_reads_the_identity_shm_again_and_registers() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (mut node, _state) = test_node_with_identity(&identity);
        let (flaky, reads) = flaky_ilk_tenant(2);
        node.ilk_tenant = flaky;
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(reply["success"], true, "{reply}");
        assert_eq!(identity.calls(), 1);
        assert_eq!(shm_reads(&reads), 3);
    }

    /// FINDINGS A-303: a handoff reads the tenant of its case once, and its registration takes
    /// that tenant, so a handoff spends one `SHM_READ_RETRY` before `REGISTER_DEADLINE`, under
    /// io.api's 10 s. A region that cannot be read after that read costs the handoff nothing.
    #[tokio::test]
    async fn a_handoff_reads_the_tenant_of_its_case_once() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (mut node, _state) = test_node_with_identity(&identity);
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = reads.clone();
        let shm = test_ilk_tenant();
        node.ilk_tenant = Arc::new(move |ilk_id: &str| {
            if counted.fetch_add(1, Ordering::SeqCst) == 0 {
                shm(ilk_id)
            } else {
                IlkTenantRead::Unreadable("identity SHM seqlock read timeout".to_string())
            }
        });
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, Some(TEST_TENANT))).await;
        assert_eq!(reply["success"], true, "{reply}");
        assert_eq!(identity.calls(), 1);
        assert_eq!(shm_reads(&reads), 1);
    }

    #[tokio::test]
    async fn handoff_without_src_ilk_is_an_invalid_request() {
        let (node, state) = test_node_with_state();
        let mut msg = structured_handoff(TEST_ILK, Some(TEST_TENANT));
        msg.meta.src_ilk = None;
        let reply = structured_reply(&node, msg).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "invalid_request");
        assert!(state.0.lock().expect("thread state").is_empty());
    }

    #[tokio::test]
    async fn a_failed_handoff_keeps_the_tenant_of_its_case() {
        // No tenant_id in the handoff: the case's comes from its ILK. The registration fails (no
        // identity bridge here, a failure that may pass) and the case keeps its tenant for the
        // retry.
        let (node, state) = test_node_with_state();
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "identity_unavailable");
        let kept = state.0.lock().expect("thread state").get(TEST_ILK).cloned();
        let kept = kept.expect("the failed case keeps its state");
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["tenant_id"], TEST_TENANT);

        // The retry, again without tenant_id, still knows its tenant.
        let retry = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(retry["error_code"], "identity_unavailable");
        let kept = state.0.lock().expect("thread state").get(TEST_ILK).cloned();
        assert_eq!(kept.expect("state")["tenant_id"], TEST_TENANT);
    }

    #[tokio::test]
    async fn frontdesk_handoff_logs_carry_no_personal_data() {
        let node = test_node();
        let mut msg = sample_user_request_with_context(
            json!({ "thread_id": "frontdesk-thread-privacy-1" }),
            Some(TEST_ILK),
        );
        msg.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": {
                "display_name": "Jane Secret",
                "email": "jane.secret@example.com",
                "phone": "+5491100009999",
                "company_name": "Secret Company Inc",
                "attributes": { "crm_customer_id": "crm-secret-42" }
            },
            "tenant_id": TEST_TENANT
        });
        let (logs, _guard) = LogCapture::start();
        node.on_message(msg)
            .await
            .expect("handoff should not fail")
            .expect("response should exist");

        let text = logs.text();
        assert_no_personal_data(&text);
        assert!(text.contains("frontdesk handoff register FAILED"));
    }

    #[tokio::test]
    async fn incoming_user_message_log_has_no_text_or_sender_id() {
        let node = test_node();
        let mut msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-privacy-2",
                "io": { "sender": { "kind": "whatsapp", "id": "+5491100009999" } }
            }),
            Some(TEST_ILK),
        );
        msg.payload = json!({
            "type": "text",
            "content": "I am Jane Secret, jane.secret@example.com"
        });
        let (logs, _guard) = LogCapture::start();
        // Nobody asked the frontdesk to register this person: refused for good.
        let refusal = node
            .on_message(msg)
            .await
            .expect("on_message should not fail")
            .expect("a refusal");
        assert_eq!(refusal.meta.msg.as_deref(), Some("NOT_TAKEN"));
        assert_eq!(refusal.payload["reason"], NO_REGISTRATION);
        assert_eq!(refusal.payload["retryable"], false);

        let text = logs.text();
        assert_no_personal_data(&text);
        assert!(text.contains("incoming user message"));
        assert!(text.contains("whatsapp"));
    }

    // ---- only an email the channel vouches for identifies a person (hardening §7, A-42) ----

    #[test]
    fn a_vouched_email_is_the_persons_email_and_any_other_a_claim() {
        let candidate = || IlkRegisterIdentityCandidate {
            name: "Ana".to_string(),
            email: Some("ana@example.com".to_string()),
            phone: None,
            company_name: None,
            attributes: None,
        };
        let vouched = person_identification(candidate(), Some("Ana@Example.com"));
        assert_eq!(vouched["email"], "Ana@Example.com");
        assert!(vouched["claimed_email"].is_null());
        let claimed = person_identification(candidate(), None);
        assert!(claimed["email"].is_null());
        assert_eq!(claimed["claimed_email"], "ana@example.com");
        assert_eq!(claimed["display_name"], "Ana");
        // Another email typed beside the vouched one stays a claim.
        let both = person_identification(candidate(), Some("ana@work.example.com"));
        assert_eq!(both["email"], "ana@work.example.com");
        assert_eq!(both["claimed_email"], "ana@example.com");
        // A registration asks for the name alone: no email typed, none claimed
        // (docs/registration-by-capability-v1.md §6, detail 8).
        for typed in [None, Some("  ".to_string())] {
            let named = person_identification(
                IlkRegisterIdentityCandidate {
                    email: typed,
                    ..candidate()
                },
                None,
            );
            assert_eq!(named["display_name"], "Ana");
            assert!(named["email"].is_null());
            assert!(named["claimed_email"].is_null());
        }
    }

    #[tokio::test]
    async fn a_handoff_is_taken_only_from_an_io_node() {
        let (node, state) = test_node_with_state();
        for sender in [
            None,
            Some("AI.support@motherbee"),
            Some("WF.onboarding@motherbee"),
            Some("SY.admin@motherbee"),
        ] {
            let mut msg = structured_handoff(TEST_ILK, None);
            msg.routing.src_l2_name = sender.map(ToString::to_string);
            let (logs, _guard) = LogCapture::start();
            let reply = structured_reply(&node, msg).await;
            assert_eq!(reply["success"], false, "{sender:?}");
            assert_eq!(reply["error_code"], "invalid_request", "{sender:?}");
            let text = logs.text();
            assert!(text.contains("frontdesk handoff refused"), "{text}");
            assert!(!text.contains("sending ILK_REGISTER"), "{text}");
            assert!(state.0.lock().expect("thread state").is_empty());
        }
        // From an IO node the same handoff goes on to ILK_REGISTER (here it fails: no bridge).
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.routing.src_l2_name = Some("IO.api@motherbee".to_string());
        let reply = structured_reply(&node, msg).await;
        assert_eq!(reply["error_code"], "identity_unavailable");
    }

    #[tokio::test]
    async fn a_handoff_registers_the_email_it_carries_as_vouched() {
        let (node, _state) = test_node_with_state();
        let (logs, _guard) = LogCapture::start();
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(
            reply["error_code"], "identity_unavailable",
            "it reached ILK_REGISTER"
        );
        let text = logs.text();
        assert!(text.contains("sending ILK_REGISTER to identity"), "{text}");
        assert!(
            text.contains("\"email\"") && !text.contains("claimed_email"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_handoff_without_an_email_keeps_a_typed_one_claimed() {
        // The person typed a name and an email in the conversation, which the LLM kept in the
        // thread state; then the IO node's first-contact gate hands them over with no email.
        let (node, state) = test_node_with_state();
        state.0.lock().expect("thread state").insert(
            TEST_ILK.to_string(),
            json!({"status": "collecting",
                   "collected": {"name": "Ana", "email": "ana@example.com"}}),
        );
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.payload["subject"] = json!({ "attributes": { "channel_type": "slack" } });
        let (logs, _guard) = LogCapture::start();
        let reply = structured_reply(&node, msg).await;
        assert_eq!(
            reply["error_code"], "identity_unavailable",
            "it reached ILK_REGISTER"
        );
        let text = logs.text();
        assert!(text.contains("sending ILK_REGISTER to identity"), "{text}");
        assert!(
            text.contains("\"claimed_email\"") && !text.contains("\"email\""),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_handoff_payload_without_its_producers_mark_is_no_handoff() {
        // An IO node relays a payload someone else wrote in the handoff's shape, unmarked.
        let (node, state) = test_node_with_state();
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.meta.msg = None;
        let (logs, _guard) = LogCapture::start();
        let refusal = node
            .on_message(msg)
            .await
            .expect("on_message")
            .expect("a refusal");
        assert_eq!(refusal.meta.msg.as_deref(), Some("NOT_TAKEN"));
        assert_eq!(refusal.payload["retryable"], false);
        let text = logs.text();
        assert!(text.contains("frontdesk: not a handoff"), "{text}");
        assert!(!text.contains("deterministic path"), "{text}");
        assert!(!text.contains("sending ILK_REGISTER"), "{text}");
        assert!(state.0.lock().expect("thread state").is_empty());
    }

    #[tokio::test]
    async fn a_vouched_email_waits_for_its_case_where_only_code_writes() {
        let (node, state) = test_node_with_state();
        let key = vouched_email_key(TEST_ILK);
        // An IO node hands the person over with an email but no name: the case waits for it.
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.payload["subject"] = json!({ "email": "ana@example.com" });
        let reply = structured_reply(&node, msg).await;
        assert_eq!(reply["error_code"], "missing_required_fields");
        let kept = state.0.lock().expect("thread state").get(&key).cloned();
        assert_eq!(kept.expect("kept")["email"], "ana@example.com");

        // A registration's turn registers the vouched email, and a typed one only as a claim.
        let register = node.register_tool(&turn_ctx());
        let (logs, guard) = LogCapture::start();
        let out = register
            .call(json!({
                "src_ilk": TEST_ILK,
                "identity_candidate": {"name": "Ana", "email": "other@example.com"}
            }))
            .await
            .expect("tool call");
        assert_eq!(out["status"], "error", "no identity bridge here");
        let text = logs.text();
        drop(guard);
        assert!(
            text.contains("\"email\"") && text.contains("\"claimed_email\""),
            "{text}"
        );

        // So does a later handoff without an email; a failed registration keeps the record.
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.payload["subject"] = json!({ "display_name": "Ana" });
        let (logs, _guard) = LogCapture::start();
        let reply = structured_reply(&node, msg).await;
        assert_eq!(
            reply["error_code"], "identity_unavailable",
            "it reached ILK_REGISTER"
        );
        let text = logs.text();
        assert!(
            text.contains("\"email\"") && !text.contains("claimed_email"),
            "{text}"
        );
        assert!(state.0.lock().expect("thread state").contains_key(&key));
    }

    #[tokio::test]
    async fn the_tools_never_act_on_an_ilk_the_model_names() {
        // A message without src_ilk: ilk_register registers nobody, whatever ILK the model names.
        let (node, state) = test_node_with_state();
        state.0.lock().expect("thread state").insert(
            vouched_email_key(TEST_ILK),
            json!({ "email": "ana@example.com" }),
        );
        let register = node.register_tool(&BehaviorContext::default());
        let (logs, guard) = LogCapture::start();
        let out = register
            .call(json!({
                "src_ilk": TEST_ILK,
                "identity_candidate": {"name": "Ana", "email": "ana@example.com"}
            }))
            .await
            .expect("tool call");
        let text = logs.text();
        drop(guard);
        assert_eq!(out["status"], "error");
        assert_eq!(out["error_code"], "missing_src_ilk");
        assert!(!text.contains("sending ILK_REGISTER"), "{text}");
        assert!(state
            .0
            .lock()
            .expect("thread state")
            .contains_key(&vouched_email_key(TEST_ILK)));

        // With the case's ILK, the one the model names is ignored: the case's is registered.
        let tool = test_tool(Some(TEST_ILK));
        let (logs, _guard) = LogCapture::start();
        tool.call(json!({
            "src_ilk": UNKNOWN_ILK,
            "identity_candidate": {"name": "Ana", "email": "ana@example.com"}
        }))
        .await
        .expect("tool call");
        let text = logs.text();
        assert!(text.contains("sending ILK_REGISTER to identity"), "{text}");
        assert!(
            text.contains(TEST_ILK) && !text.contains(UNKNOWN_ILK),
            "{text}"
        );
    }

    // ---- a registration that fails for a reason that may pass is retried (A-216) ----

    /// One answer of the scripted SY.identity.
    #[derive(Debug, Clone, Copy)]
    enum IdentityAnswer {
        Registered,
        /// SY.identity answers with this error code.
        Rejected(&'static str),
        /// The router finds no SY.identity, as while a deploy restarts it.
        Unreachable,
        /// SY.identity answers with this error code after this long, unless the call's timeout
        /// comes first.
        Late(Duration, &'static str),
        /// SY.identity never answers: the call waits out its timeout.
        Silent,
    }

    /// SY.identity as a test scripts it: one answer per call, the last one repeated. It keeps the
    /// timeout each call was given, and what each asked: its action and its payload.
    struct ScriptedIdentity {
        answers: Vec<IdentityAnswer>,
        calls: std::sync::atomic::AtomicUsize,
        timeouts: Mutex<Vec<Duration>>,
        asked: Mutex<Vec<(String, Value)>>,
    }

    impl ScriptedIdentity {
        fn new(answers: &[IdentityAnswer]) -> Arc<Self> {
            Arc::new(Self {
                answers: answers.to_vec(),
                calls: std::sync::atomic::AtomicUsize::new(0),
                timeouts: Mutex::new(Vec::new()),
                asked: Mutex::new(Vec::new()),
            })
        }

        /// The action of each call, in order.
        fn actions(&self) -> Vec<String> {
            self.asked
                .lock()
                .expect("asked")
                .iter()
                .map(|(action, _)| action.clone())
                .collect()
        }

        /// The payload of the call number `call`, from 0.
        fn payload(&self, call: usize) -> Value {
            self.asked.lock().expect("asked")[call].1.clone()
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn timeouts(&self) -> Vec<Duration> {
            self.timeouts.lock().expect("timeouts").clone()
        }
    }

    /// What the dispatcher answers when no reply came within the call's timeout.
    fn identity_timeout(identity: &GovIdentityConfig, action: &str) -> IdentityError {
        IdentityError::ActionTimeout {
            action: action.to_string(),
            trace_id: "trace-identity-timeout".to_string(),
            target: identity.target.clone(),
            timeout_ms: u64::try_from(identity.timeout.as_millis()).unwrap_or(u64::MAX),
        }
    }

    #[async_trait]
    impl IdentityCaller for ScriptedIdentity {
        async fn call_ok(
            &self,
            identity: &GovIdentityConfig,
            action: &str,
            payload: Value,
        ) -> std::result::Result<fluxbee_sdk::IdentitySystemResult, IdentityError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            self.timeouts
                .lock()
                .expect("timeouts")
                .push(identity.timeout);
            self.asked
                .lock()
                .expect("asked")
                .push((action.to_string(), payload.clone()));
            let answer = self
                .answers
                .get(call)
                .or(self.answers.last())
                .copied()
                .expect("a scripted answer");
            match answer {
                IdentityAnswer::Silent => {
                    tokio::time::sleep(identity.timeout).await;
                    Err(identity_timeout(identity, action))
                }
                IdentityAnswer::Late(after, _) if after >= identity.timeout => {
                    tokio::time::sleep(identity.timeout).await;
                    Err(identity_timeout(identity, action))
                }
                IdentityAnswer::Late(after, error_code) => {
                    tokio::time::sleep(after).await;
                    Err(IdentityError::SystemRejected {
                        action: action.to_string(),
                        error_code: error_code.to_string(),
                        message: "scripted late rejection".to_string(),
                    })
                }
                IdentityAnswer::Registered => Ok(fluxbee_sdk::IdentitySystemResult {
                    payload: json!({
                        "status": "ok",
                        "ilk_id": payload["ilk_id"],
                        "tenant_id": payload["tenant_id"],
                        "registration_status": "complete",
                        "merged": false
                    }),
                    effective_target: identity.target.clone(),
                    trace_id: format!("trace-identity-{call}"),
                }),
                IdentityAnswer::Rejected(error_code) => Err(IdentityError::SystemRejected {
                    action: action.to_string(),
                    error_code: error_code.to_string(),
                    message: "scripted rejection".to_string(),
                }),
                IdentityAnswer::Unreachable => Err(IdentityError::Unreachable {
                    reason: "NODE_NOT_FOUND".to_string(),
                    original_dst: identity.target.clone(),
                }),
            }
        }
    }

    fn test_node_with_identity(
        identity: &Arc<ScriptedIdentity>,
    ) -> (GenericAiNode, Arc<MemoryThreadState>) {
        let (mut node, state) = test_node_with_state();
        node.gov_identity_bridge = Some(identity.clone() as Arc<dyn IdentityCaller>);
        (node, state)
    }

    fn tool_with_identity(identity: &Arc<ScriptedIdentity>) -> IlkRegisterTool {
        let mut tool = test_tool(Some(TEST_ILK));
        tool.bridge = Some(identity.clone() as Arc<dyn IdentityCaller>);
        tool
    }

    fn register_ana() -> Value {
        json!({ "identity_candidate": { "name": "Ana", "email": "ana@example.com" } })
    }

    fn kept_case(state: &MemoryThreadState) -> Value {
        state
            .0
            .lock()
            .expect("thread state")
            .get(TEST_ILK)
            .cloned()
            .expect("the case's state")
    }

    /// The retries take a few seconds in all, within one deadline under what io.api waits for a
    /// handoff's answer: each attempt's timeout is the identity's or the time left, and no retry
    /// starts with less than `min_attempt` left.
    #[test]
    fn a_transient_failure_is_retried_for_a_few_seconds() {
        let ms = Duration::from_millis;
        let retry = REGISTER_RETRY;
        assert_eq!(retry.wait_before_retry(1, ms(10)), Some(ms(500)));
        assert_eq!(retry.wait_before_retry(2, ms(520)), Some(ms(1_000)));
        assert_eq!(retry.wait_before_retry(3, ms(1_530)), Some(ms(2_000)));
        // Three retries, then the waits run out.
        assert_eq!(retry.wait_before_retry(4, ms(3_540)), None);
        // A retry that would start with less than 1 s left is not sent.
        assert_eq!(retry.wait_before_retry(1, ms(6_400)), Some(ms(500)));
        assert_eq!(retry.wait_before_retry(1, ms(6_600)), None);
        assert_eq!(retry.wait_before_retry(3, ms(5_500)), None);
        // An attempt that waited out the identity's timeout ran out of time.
        let identity_timeout = GovIdentityConfig::default().timeout;
        assert_eq!(retry.wait_before_retry(1, identity_timeout), None);
        // The first attempt gets the deadline, a later one what is left of it.
        assert_eq!(
            retry.attempt_timeout(identity_timeout, ms(0)),
            retry.deadline
        );
        assert_eq!(
            retry.attempt_timeout(identity_timeout, ms(3_500)),
            ms(4_500)
        );
        assert_eq!(retry.attempt_timeout(ms(2_000), ms(3_500)), ms(2_000));
        assert!(!retry
            .attempt_timeout(identity_timeout, retry.deadline)
            .is_zero());
        let waits: Duration = retry.backoff.iter().sum();
        assert!(waits + retry.min_attempt <= retry.deadline, "{waits:?}");
        // Under what io.api waits for a handoff's answer.
        assert!(retry.deadline < Duration::from_secs(10));
    }

    /// Short enough for a test to wait it out.
    const SHORT_DEADLINE_RETRY: RegisterRetry = RegisterRetry {
        backoff: &[Duration::from_millis(20); 3],
        deadline: Duration::from_millis(400),
        min_attempt: Duration::from_millis(100),
    };

    /// Room for the scheduler over a deadline.
    const SLACK: Duration = Duration::from_millis(250);

    /// The attempts share one deadline: SY.identity that does not answer costs the deadline, never
    /// a timeout per attempt; a retry gets only the time left; none starts with too little left.
    #[tokio::test]
    async fn the_attempts_of_a_registration_share_one_deadline() {
        let retry = SHORT_DEADLINE_RETRY;
        // At once unreachable, then silent: the second attempt gets what is left.
        let identity =
            ScriptedIdentity::new(&[IdentityAnswer::Unreachable, IdentityAnswer::Silent]);
        let mut tool = tool_with_identity(&identity);
        tool.retry = retry;
        let started = std::time::Instant::now();
        let out = tool.call(register_ana()).await.expect("tool call");
        let took = started.elapsed();
        assert_eq!(out["error_code"], "TIMEOUT");
        assert_eq!(out["retryable"], true);
        assert_eq!(identity.calls(), 2);
        let timeouts = identity.timeouts();
        assert!(timeouts[0] <= retry.deadline, "{timeouts:?}");
        assert!(
            timeouts[1] <= retry.deadline - retry.backoff[0],
            "{timeouts:?}"
        );
        assert!(took < retry.deadline + SLACK, "{took:?}");

        // A late answer that leaves too little for another attempt: none is sent.
        let identity = ScriptedIdentity::new(&[
            IdentityAnswer::Late(Duration::from_millis(320), "DB_NOT_READY"),
            IdentityAnswer::Registered,
        ]);
        let mut tool = tool_with_identity(&identity);
        tool.retry = retry;
        let out = tool.call(register_ana()).await.expect("tool call");
        assert_eq!(out["error_code"], "DB_NOT_READY");
        assert_eq!(identity.calls(), 1);
    }

    /// The same deadline on both paths: a handoff and a registration's `ilk_register` answer
    /// within it when SY.identity does not answer, and the handoff's case stays open.
    #[tokio::test]
    async fn a_handoff_and_a_conversation_answer_within_the_deadline() {
        let retry = SHORT_DEADLINE_RETRY;
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Silent]);
        let (mut node, state) = test_node_with_identity(&identity);
        node.register_retry = retry;

        let started = std::time::Instant::now();
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert!(started.elapsed() < retry.deadline + SLACK);
        assert_eq!(reply["error_code"], "identity_unavailable");
        assert_eq!(kept_case(&state)["status"], "awaiting_confirmation");

        let started = std::time::Instant::now();
        let out = register_in_turn(&node, &turn_ctx()).await;
        assert!(started.elapsed() < retry.deadline + SLACK);
        assert_eq!(out["error_code"], "TIMEOUT");
        // One attempt each: the first used the whole deadline.
        assert_eq!(identity.calls(), 2);
    }

    #[tokio::test]
    async fn ilk_register_sends_a_transient_failure_again_until_it_registers() {
        let identity = ScriptedIdentity::new(&[
            IdentityAnswer::Unreachable,
            IdentityAnswer::Rejected("NOT_PRIMARY"),
            IdentityAnswer::Rejected("DB_NOT_READY"),
            IdentityAnswer::Registered,
        ]);
        let out = tool_with_identity(&identity)
            .call(register_ana())
            .await
            .expect("tool call");
        assert_eq!(out["status"], "ok");
        assert_eq!(identity.calls(), 4);
    }

    /// A failure that lasts past the retries is answered as one that may pass: the case stays
    /// open, awaiting the confirmation that retries it, and the answer says it could not be done
    /// right now. The handoff sent again registers the person.
    #[tokio::test]
    async fn a_transient_failure_that_lasts_leaves_the_case_awaiting_confirmation() {
        let attempts = 1 + REGISTER_RETRY.backoff.len();
        let mut answers = vec![IdentityAnswer::Rejected("DB_NOT_READY"); attempts];
        answers.push(IdentityAnswer::Registered);
        let identity = ScriptedIdentity::new(&answers);

        let out = tool_with_identity(&identity)
            .call(register_ana())
            .await
            .expect("tool call");
        assert_eq!(identity.calls(), attempts);
        assert_eq!(out["status"], "error");
        assert_eq!(out["error_code"], "DB_NOT_READY");
        assert_eq!(out["retryable"], true);

        let identity = ScriptedIdentity::new(&answers);
        let (node, state) = test_node_with_identity(&identity);
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(identity.calls(), attempts);
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "identity_unavailable");
        assert!(
            reply["human_message"]
                .as_str()
                .is_some_and(|text| text.contains("right now")),
            "{reply}"
        );
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["register_attempted"], false);
        assert_eq!(kept["register_error"]["error_code"], "DB_NOT_READY");

        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(reply["success"], true);
        assert!(state
            .0
            .lock()
            .expect("thread state")
            .get(TEST_ILK)
            .is_none());
    }

    /// A final verdict is sent once, and it closes the case.
    #[tokio::test]
    async fn a_final_failure_is_not_retried_and_closes_the_case() {
        let identity = ScriptedIdentity::new(&[
            IdentityAnswer::Rejected("TENANT_PENDING"),
            IdentityAnswer::Registered,
        ]);
        let out = tool_with_identity(&identity)
            .call(register_ana())
            .await
            .expect("tool call");
        assert_eq!(identity.calls(), 1);
        assert_eq!(out["error_code"], "TENANT_PENDING");
        assert_eq!(out["retryable"], false);

        let identity = ScriptedIdentity::new(&[
            IdentityAnswer::Rejected("TENANT_PENDING"),
            IdentityAnswer::Registered,
        ]);
        let (node, state) = test_node_with_identity(&identity);
        let reply = structured_reply(&node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(identity.calls(), 1);
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "register_failed");
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "completed_error");
        assert_eq!(kept["register_attempted"], true);
        assert_eq!(kept["register_error"]["error_code"], "TENANT_PENDING");
    }

    /// A registration's turn of the test case.
    fn turn_ctx() -> BehaviorContext {
        BehaviorContext {
            src_ilk: Some(TEST_ILK.to_string()),
            ..BehaviorContext::default()
        }
    }

    /// The model's `ilk_register` in a registration's turn, as the runner calls it.
    async fn register_in_turn(node: &GenericAiNode, ctx: &BehaviorContext) -> Value {
        node.register_tool(ctx)
            .call(register_ana())
            .await
            .expect("tool call")
    }

    /// FINDINGS A-303: in a registration's turn, a case whose tenant cannot be read, after reading
    /// the identity SHM again, is the turn's attempt: the tool sends nothing and answers
    /// retryable, the turn keeps that answer, and a later call in the turn gets it and reads
    /// nothing again. Another turn, once the region reads, registers.
    #[tokio::test]
    async fn a_turn_whose_case_tenant_cannot_be_read_keeps_that_answer() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (mut node, _state) = test_node_with_identity(&identity);
        let (unreadable, reads) = flaky_ilk_tenant(usize::MAX);
        node.ilk_tenant = unreadable;

        let ctx = turn_ctx();
        let out = register_in_turn(&node, &ctx).await;
        assert_eq!(out["status"], "error");
        assert_eq!(out["error_code"], CASE_TENANT_UNREADABLE);
        assert_eq!(out["retryable"], true);
        let turn_reads = shm_reads(&reads);
        assert_eq!(turn_reads, 1 + NO_WAIT_SHM_RETRY.backoff.len());
        let again = register_in_turn(&node, &ctx).await;
        assert_eq!(again, out);
        assert_eq!(shm_reads(&reads), turn_reads, "a later call reads nothing");
        assert_eq!(identity.calls(), 0);
        assert_eq!(ctx.registration(), Some(out));

        node.ilk_tenant = test_ilk_tenant();
        let out = register_in_turn(&node, &turn_ctx()).await;
        assert_eq!(out["status"], "ok", "{out}");
        assert_eq!(identity.calls(), 1);
    }

    /// At most one ILK_REGISTER per turn, whatever the model does: a later `ilk_register` in the
    /// turn gets the answer of the turn's registration and sends nothing, so it can neither
    /// register again without the vouched email the first one used nor turn a registration into a
    /// failure. A call that sent nothing does not count, and the turn's result is its attempt's.
    #[tokio::test]
    async fn a_turn_sends_at_most_one_registration() {
        let identity = ScriptedIdentity::new(&[
            IdentityAnswer::Registered,
            IdentityAnswer::Rejected("DB_NOT_READY"),
        ]);
        let (node, state) = test_node_with_identity(&identity);
        state.0.lock().expect("thread state").insert(
            vouched_email_key(TEST_ILK),
            json!({ "email": "ana@example.com" }),
        );
        let ctx = turn_ctx();
        let register = node.register_tool(&ctx);

        let unnamed = register
            .call(json!({ "identity_candidate": { "name": " ", "email": "ana@example.com" } }))
            .await
            .expect("tool call");
        assert_eq!(unnamed["error_code"], "invalid_identity_candidate");
        assert_eq!(identity.calls(), 0);
        assert_eq!(ctx.registration(), None);

        let first = register.call(register_ana()).await.expect("tool call");
        assert_eq!(first["status"], "ok");
        let again = register.call(register_ana()).await.expect("tool call");
        assert_eq!(again, first);
        assert_eq!(identity.calls(), 1);
        assert_eq!(ctx.registration(), Some(first));
    }

    // ---- every fixed text in English; the model answers in the person's language (A-214) ----

    /// Spanish words the old fixed texts used, and accents: none is English.
    fn assert_english(text: &str) {
        const SPANISH: &str = "el la los las de del que tu este esta para con por una ya pude \
            puedo necesito nombre registro registrado estabas correctamente momento";
        assert!(text.is_ascii(), "{text:?}");
        let words = text
            .split(|c: char| !c.is_ascii_alphabetic())
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>();
        for spanish in SPANISH.split_whitespace() {
            assert!(
                !words.iter().any(|word| word == spanish),
                "{text:?} has {spanish:?}"
            );
        }
    }

    #[tokio::test]
    async fn every_fixed_text_is_english() {
        let mut texts = Vec::new();
        for missing in [
            &["display_name"][..],
            &["email"],
            &["display_name", "email"],
        ] {
            let missing = missing.iter().map(ToString::to_string).collect::<Vec<_>>();
            texts.push(frontdesk_missing_fields_message(&missing));
        }
        for merged in [false, true] {
            let registered = json!({
                "status": "ok",
                "identity_payload": { "status": "ok", "ilk_id": TEST_ILK, "merged": merged }
            });
            texts.push(
                build_frontdesk_result_from_register_response(
                    &registered,
                    Some(TEST_ILK.to_string()),
                )
                .human_message,
            );
        }
        for error_code in [
            "UNREACHABLE",
            CASE_TENANT_MISSING,
            TENANT_ROOT_NOT_REGISTRABLE,
            CASE_TENANT_MISMATCH,
            "INVALID_TENANT",
            "TENANT_PENDING",
        ] {
            texts.push(register_failure(error_code).human_message);
        }
        // The handoff's refusals: a sender that is not an IO node, an operation it does not run.
        let (node, _state) = test_node_with_state();
        let mut not_io = structured_handoff(TEST_ILK, None);
        not_io.routing.src_l2_name = Some("AI.support@motherbee".to_string());
        let mut other_operation = structured_handoff(TEST_ILK, None);
        other_operation.payload["operation"] = json!("merge_registration");
        for msg in [not_io, other_operation] {
            let reply = structured_reply(&node, msg).await;
            assert_eq!(reply["error_code"], "invalid_request");
            texts.push(reply["human_message"].as_str().expect("text").to_string());
        }
        // What an ED reads of a registration's result that carries no message of the person.
        let request =
            registration_request_of(&door_request(ED_ILK, ED_NODE, "thread:a")).expect("a request");
        for reason in [
            None,
            Some(NotRegistered::NotGiven),
            Some(NotRegistered::WroteElsewhere),
            Some(NotRegistered::NeverAsked),
            Some(NotRegistered::Failed),
        ] {
            texts.push(RegistrationResult::of(&request, reason, &request.conversation).line());
        }
        assert_eq!(texts.len(), 18);
        for text in &texts {
            assert_english(text);
        }
    }

    /// The question is written in the language its turn names, the default one of the ED that
    /// asked: the prompt names none.
    #[test]
    fn the_prompt_names_no_language() {
        let prompt = frontdesk_default_instructions().to_lowercase();
        for language in [
            "spanish", "english", "español", "espanol", "inglés", "ingles",
        ] {
            assert!(!prompt.contains(language), "{language}");
        }
        assert!(prompt.contains("in the language the turn names"));
    }

    /// The prompt asks for the name alone, once, and leaves what happened to the tool
    /// (docs/registration-by-capability-v1.md §6, detail 8): its two turns are the two the code
    /// names.
    #[test]
    fn the_prompt_asks_for_the_name_alone() {
        let prompt = frontdesk_default_instructions();
        assert!(prompt.contains("You never ask for an email"));
        assert!(prompt.contains("call ilk_register once with that name"));
        assert!(prompt.contains("call no tool"));
        assert!(prompt.contains("never name an ILK"));
        assert!(!prompt.contains("thread_state"));
        for (turn, named) in [
            (QUESTION_TURN, "Turn \"write the question\""),
            (ANSWER_TURN, "Turn \"read the answer\""),
        ] {
            assert!(prompt.contains(named), "{named}");
            let words = named.trim_start_matches("Turn \"").trim_end_matches('"');
            assert!(turn.contains(words), "{turn}");
        }
    }

    // ---- a registration a capability asks for (docs/registration-by-capability-v1.md §6) ----

    /// The capability's door, as its router stamps it, and its ILK.
    const DOOR: &str = "WF.imprenta.ed33nqduod@worker1";
    const DOOR_ILK: &str = "ilk:99999999-9999-4999-8999-999999999999";
    /// Two EDs of the person's tenant, each with its conscious.
    const ED_ILK: &str = "ilk:77777777-7777-4777-8777-777777777777";
    const ED_NODE: &str = "AI.ed33nqduod@worker1";
    const OTHER_ED_ILK: &str = "ilk:88888888-8888-4888-8888-888888888888";
    const OTHER_ED_NODE: &str = "AI.ed363xzufv@worker1";
    /// The IO node the person writes through.
    const IO_NODE: &str = "IO.imap.ed33nqduod@worker1";

    /// The identity SHM of a registration's tests: the person (TEST_ILK) in `person_status`, two
    /// EDs of their tenant, and the door, a capability of every ED of that tenant.
    fn registration_ilks(person_status: &'static str) -> IlkListLookup {
        Arc::new(move || {
            let mut person = region_ilk(TEST_ILK, TEST_TENANT);
            person.registration_status = person_status.to_string();
            let ed = |ilk_id: &str, node: &str| {
                let mut ed = region_ilk(ilk_id, TEST_TENANT);
                ed.registration_status = "complete".to_string();
                ed.is_virtual = true;
                ed.handler_node = Some(node.to_string());
                ed
            };
            let mut door = region_ilk(DOOR_ILK, TEST_TENANT);
            door.ilk_type = "agent".to_string();
            door.registration_status = "complete".to_string();
            door.handler_node = Some(DOOR.to_string());
            door.work_role = Some("capability".to_string());
            Ok::<Vec<fluxbee_sdk::IdentityIlkOption>, String>(vec![
                person,
                ed(ED_ILK, ED_NODE),
                ed(OTHER_ED_ILK, OTHER_ED_NODE),
                door,
            ])
        })
    }

    /// What the frontdesk sent that is no turn's answer: each question (its conversation, its
    /// payload) and each result (its ED's conscious, the result, its payload). With
    /// `refuse_asks`, no question goes out.
    #[derive(Default)]
    struct SentRecord {
        asks: Mutex<Vec<(CapabilityConversation, Value)>>,
        tells: Mutex<Vec<(String, RegistrationResult, Value)>>,
        refuse_asks: bool,
    }

    impl SentRecord {
        fn asks(&self) -> Vec<(CapabilityConversation, Value)> {
            self.asks.lock().expect("asks").clone()
        }

        fn tells(&self) -> Vec<(String, RegistrationResult, Value)> {
            self.tells.lock().expect("tells").clone()
        }
    }

    #[async_trait]
    impl RegistrationSend for SentRecord {
        async fn ask(
            &self,
            conversation: &CapabilityConversation,
            payload: Value,
        ) -> fluxbee_ai_sdk::Result<String> {
            if self.refuse_asks {
                return Err(AiSdkError::Protocol(
                    "the router's link is down: nothing was sent".to_string(),
                ));
            }
            self.asks
                .lock()
                .expect("asks")
                .push((conversation.clone(), payload));
            Ok("trace-question".to_string())
        }

        async fn tell(
            &self,
            ed_node: &str,
            result: &RegistrationResult,
            payload: Value,
        ) -> fluxbee_ai_sdk::Result<String> {
            self.tells
                .lock()
                .expect("tells")
                .push((ed_node.to_string(), result.clone(), payload));
            Ok("trace-result".to_string())
        }
    }

    /// A frontdesk for a registration's tests: its state in memory, a scripted SY.identity, the
    /// tests' identity SHM, an echo for a model, the first ED's language known, and what it sends
    /// kept.
    struct RegistrationRig {
        node: GenericAiNode,
        state: Arc<MemoryThreadState>,
        identity: Arc<ScriptedIdentity>,
        sent: Arc<SentRecord>,
    }

    impl RegistrationRig {
        async fn new(person_status: &'static str, answers: &[IdentityAnswer]) -> Self {
            Self::sending(person_status, answers, SentRecord::default()).await
        }

        async fn sending(
            person_status: &'static str,
            answers: &[IdentityAnswer],
            sent: SentRecord,
        ) -> Self {
            let identity = ScriptedIdentity::new(answers);
            let (mut node, state) = test_node_with_identity(&identity);
            let sent = Arc::new(sent);
            node.outbox = sent.clone() as Arc<dyn RegistrationSend>;
            node.ilks = registration_ilks(person_status);
            node.ed_language = Arc::new(|ed: &fluxbee_sdk::IdentityIlkOption| {
                (ed.ilk_id == ED_ILK).then(|| "es".to_string())
            });
            *node.behavior.write().await = Some(NodeBehavior::Echo);
            Self {
                node,
                state,
                identity,
                sent,
            }
        }

        /// Gives the node `msg`, and what it answers its sender.
        async fn take(&self, msg: Message) -> Option<Message> {
            self.node.on_message(msg).await.expect("on_message")
        }

        /// The registration the frontdesk keeps for the person, if it keeps one.
        fn kept(&self) -> Option<Registration> {
            self.state
                .0
                .lock()
                .expect("thread state")
                .get(&registration_key(TEST_ILK))
                .cloned()
                .map(|kept| serde_json::from_value(kept).expect("a registration"))
        }

        /// The results sent: each ED's conscious, its status and its reason.
        fn told(&self) -> Vec<(String, String, Option<NotRegistered>)> {
            self.sent
                .tells()
                .into_iter()
                .map(|(ed_node, result, _)| (ed_node, result.status, result.reason))
                .collect()
        }
    }

    /// The person's conversation with an ED, in `thread_id`, as a door's request carries it. The
    /// name its medium shows is one of the values no log may hold (`PERSONAL_VALUES`).
    fn person_conversation(thread_id: &str) -> CapabilityConversation {
        CapabilityConversation {
            thread_id: thread_id.to_string(),
            person_ilk: Some(TEST_ILK.to_string()),
            io_node: IO_NODE.to_string(),
            ich: Some("ich:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".to_string()),
            channel: Some("email".to_string()),
            takes_answer: true,
            sender_name: Some("Jane Secret".to_string()),
        }
    }

    /// The door's `registration_request` for the person: the ED `ed_ilk` asked from `thread_id`.
    fn door_request(ed_ilk: &str, ed_node: &str, thread_id: &str) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-door".to_string(),
                src_l2_name: Some(DOOR.to_string()),
                dst: Destination::Unicast("SY.frontdesk.gov@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-door".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                msg: Some(REGISTRATION_REQUEST_MSG.to_string()),
                src_ilk: Some(TEST_ILK.to_string()),
                thread_id: Some(thread_id.to_string()),
                ..Meta::default()
            },
            payload: json!({
                "request_id": format!("req-{thread_id}"),
                "ed_ilk": ed_ilk,
                "ed_node": ed_node,
                "action": "emitir_orden",
                "conversation": person_conversation(thread_id),
            }),
        }
    }

    /// What the person writes in `thread_id`, as it reaches the frontdesk: `brought` by the
    /// router because they are being registered, which its entry in the trace says, or sent here
    /// by a node.
    fn person_message(thread_id: &str, text: &str, brought: bool) -> Message {
        let mut msg = Message {
            routing: Routing {
                src: "uuid-of-the-io-node".to_string(),
                src_l2_name: Some(IO_NODE.to_string()),
                dst: Destination::Unicast("SY.frontdesk.gov@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-person".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                src_ilk: Some(TEST_ILK.to_string()),
                thread_id: Some(thread_id.to_string()),
                ..Meta::default()
            },
            payload: json!({ "type": "text", "content": text }),
        };
        if brought {
            fluxbee_sdk::message_trace::write_entry(
                &mut msg,
                "RT.router@worker1",
                fluxbee_sdk::message_trace::TraceNote {
                    to: Some("SY.frontdesk.gov@motherbee".to_string()),
                    act: vec![fluxbee_sdk::message_trace::ACT_REGISTERING.to_string()],
                },
            );
        }
        msg
    }

    /// The frontdesk's `NOT_TAKEN` `answer` to the IO node: whether it gives the message back for
    /// the moment (`retryable`), so the node sends it again, or refuses it for good.
    fn given_back(answer: Option<Message>) -> bool {
        let answer = answer.expect("a NOT_TAKEN");
        assert_eq!(answer.meta.msg.as_deref(), Some("NOT_TAKEN"));
        assert!(matches!(
            &answer.routing.dst,
            Destination::Unicast(node) if node == "uuid-of-the-io-node"
        ));
        assert_eq!(answer.payload["reason"], NO_REGISTRATION);
        answer.payload["retryable"].as_bool().expect("retryable")
    }

    /// A door's request starts the registration: identity takes the person to `registering`, the
    /// registration is kept, and one question goes into the person's conversation, in the
    /// language of the ED that asked and with the name the medium shows. Asked again from the same
    /// conversation, nothing changes; another ED that asks is added, and the person is asked
    /// nothing more (details 1, 5 and 8). No log holds the person's name.
    #[tokio::test]
    async fn a_doors_request_starts_a_registration_and_asks_the_person_once() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        let (logs, guard) = LogCapture::start();
        assert!(rig
            .take(door_request(ED_ILK, ED_NODE, "thread:a"))
            .await
            .is_none());
        let text = logs.text();
        drop(guard);
        assert_no_personal_data(&text);
        assert!(text.contains("a registration started"), "{text}");

        assert_eq!(rig.identity.actions(), [MSG_ILK_BEGIN_REGISTRATION]);
        assert_eq!(rig.identity.payload(0), json!({ "ilk_id": TEST_ILK }));
        let asks = rig.sent.asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].0, person_conversation("thread:a"));
        let question = extract_text(&asks[0].1).expect("the question's text");
        assert_eq!(
            question,
            "Echo: Channel: email\nName the channel shows: Jane Secret\nLanguage: es"
        );
        let kept = rig.kept().expect("a registration kept");
        assert_eq!(kept.conversation, person_conversation("thread:a"));
        assert_eq!(kept.question, question);
        assert_eq!(kept.askers.len(), 1);
        assert_eq!(kept.askers[0].capability, DOOR);
        assert!(rig.sent.tells().is_empty());

        // The same ED, from the same conversation.
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        assert_eq!(rig.kept().expect("kept").askers.len(), 1);
        // Another ED, from its own conversation with the person: no language of its own here.
        rig.take(door_request(OTHER_ED_ILK, OTHER_ED_NODE, "thread:b"))
            .await;
        let kept = rig.kept().expect("kept");
        assert_eq!(kept.askers.len(), 2);
        assert_eq!(kept.askers[1].ed_node, OTHER_ED_NODE);
        assert_eq!(kept.conversation, person_conversation("thread:a"));
        assert_eq!(rig.identity.calls(), 1);
        assert_eq!(rig.sent.asks().len(), 1);
        assert!(rig.sent.tells().is_empty());
    }

    /// A request is taken only from a capability of the ED it names, as identity says, and only
    /// whole: any other is dropped, with nobody asked and nobody told.
    #[tokio::test]
    async fn a_request_is_taken_only_from_a_capability_of_its_ed() {
        let mut rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        let mut from_another_node = door_request(ED_ILK, ED_NODE, "thread:a");
        from_another_node.routing.src_l2_name = Some("WF.other@worker1".to_string());
        let for_an_ed_identity_lacks = door_request(UNKNOWN_ILK, ED_NODE, "thread:a");
        let mut takes_no_answer = door_request(ED_ILK, ED_NODE, "thread:a");
        takes_no_answer.payload["conversation"]["takes_answer"] = json!(false);
        let mut by_another_person = door_request(ED_ILK, ED_NODE, "thread:a");
        by_another_person.meta.src_ilk = Some(ED_ILK.to_string());
        for msg in [
            from_another_node,
            for_an_ed_identity_lacks,
            takes_no_answer,
            by_another_person,
        ] {
            let (logs, guard) = LogCapture::start();
            assert!(rig.take(msg).await.is_none());
            let text = logs.text();
            drop(guard);
            assert!(text.contains("WARN"), "{text}");
        }
        // The identity SHM cannot be read: whether the sender is a capability is unknown.
        rig.node.ilks = Arc::new(|| {
            Err::<Vec<fluxbee_sdk::IdentityIlkOption>, String>(
                "identity SHM seqlock read timeout".to_string(),
            )
        });
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;

        assert_eq!(rig.identity.calls(), 0);
        assert!(rig.sent.asks().is_empty());
        assert!(rig.sent.tells().is_empty());
        assert!(rig.kept().is_none());
    }

    /// The door's copy of identity was behind: a person registered already is asked nothing, and
    /// the ED is told so at once.
    #[tokio::test]
    async fn a_person_registered_already_is_told_to_its_ed_at_once() {
        for status in ["complete", "partial"] {
            let rig = RegistrationRig::new(status, &[IdentityAnswer::Registered]).await;
            rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
            let tells = rig.sent.tells();
            assert_eq!(tells.len(), 1, "{status}");
            let (ed_node, result, payload) = &tells[0];
            assert_eq!(ed_node, ED_NODE);
            assert_eq!(result.status, fluxbee_ai_sdk::REGISTERED);
            assert_eq!(result.reason, None);
            assert_eq!(result.request_id, "req-thread:a");
            assert_eq!(result.capability, DOOR);
            assert_eq!(result.action, "emitir_orden");
            assert!(!result.carries_message);
            assert_eq!(
                extract_text(payload).as_deref(),
                Some("registration_result: registered")
            );
            assert_eq!(rig.identity.calls(), 0);
            assert!(rig.sent.asks().is_empty());
            assert!(rig.kept().is_none());
        }
    }

    /// Detail 3: when the person cannot be asked, nobody was, and the ED that asked is told
    /// `never_asked`, with no registration left: identity refuses to take the person to
    /// `registering`, the model cannot write the question (no behavior, or no key), or the
    /// question does not go out, which takes the person back to `temporary` first.
    #[tokio::test]
    async fn a_question_that_cannot_be_asked_ends_as_never_asked() {
        let never_asked = vec![(
            ED_NODE.to_string(),
            fluxbee_ai_sdk::NOT_REGISTERED.to_string(),
            Some(NotRegistered::NeverAsked),
        )];

        // SY.identity refuses.
        let rig = RegistrationRig::new(
            "temporary",
            &[IdentityAnswer::Rejected("INVALID_REGISTRATION_STATUS")],
        )
        .await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        assert_eq!(rig.identity.actions(), [MSG_ILK_BEGIN_REGISTRATION]);
        assert_eq!(rig.told(), never_asked);
        assert!(rig.sent.asks().is_empty());
        assert!(rig.kept().is_none());

        // No model to write the question with: identity is not asked at all.
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        *rig.node.behavior.write().await = None;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        assert_eq!(rig.identity.calls(), 0);
        assert_eq!(rig.told(), never_asked);

        // A model with no key (here, no vault to read it from).
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        *rig.node.behavior.write().await = Some(keyless_model());
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        assert_eq!(rig.identity.calls(), 0);
        assert_eq!(rig.told(), never_asked);
        assert!(rig.kept().is_none());

        // The question does not go out: in this order, the person is taken back to temporary,
        // the registration closes, the ED is told.
        let rig = RegistrationRig::sending(
            "temporary",
            &[IdentityAnswer::Registered],
            SentRecord {
                refuse_asks: true,
                ..SentRecord::default()
            },
        )
        .await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION]
        );
        assert_eq!(rig.told(), never_asked);
        assert!(rig.kept().is_none());
        let (_, result, payload) = &rig.sent.tells()[0];
        assert!(result.asked_here && !result.carries_message);
        assert_eq!(
            extract_text(payload).as_deref(),
            Some("registration_result: not_registered (never_asked)")
        );
    }

    /// A model the node has no key for: every call of it fails before it reaches a provider.
    fn keyless_model() -> NodeBehavior {
        NodeBehavior::OpenAiChat(OpenAiChatRuntime {
            provider: AiProvider::OpenAi,
            model: "gpt-4.1-mini".to_string(),
            instructions: Some("Test instructions".to_string()),
            model_settings: ModelSettings::default(),
            base_url: None,
            immediate_memory: ImmediateMemorySection::default(),
            multimodal: false,
        })
    }

    /// Every message of the person in the registration's conversation ends it. One that gives no
    /// name ends it not registered: the person goes back to `temporary`, the registration closes,
    /// and each ED that asked is told. The ED of that conversation gets the person's message,
    /// which nobody answered, as the result's payload; another one gets a line. The IO node gets
    /// no answer: the frontdesk took the message.
    #[tokio::test]
    async fn an_answer_that_gives_no_name_ends_the_registration_not_registered() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        rig.take(door_request(OTHER_ED_ILK, OTHER_ED_NODE, "thread:b"))
            .await;

        // An echo reads no name in it.
        let asked = person_message("thread:a", "do you print banners too?", true);
        let (logs, guard) = LogCapture::start();
        assert!(rig.take(asked.clone()).await.is_none());
        let text = logs.text();
        drop(guard);
        assert!(text.contains("not registered"), "{text}");
        assert!(!text.contains("banners"), "{text}");

        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION]
        );
        assert!(rig.kept().is_none());
        let tells = rig.sent.tells();
        assert_eq!(tells.len(), 2);
        let (ed_node, here, payload) = &tells[0];
        assert_eq!(ed_node, ED_NODE);
        assert_eq!(here.status, fluxbee_ai_sdk::NOT_REGISTERED);
        assert_eq!(here.reason, Some(NotRegistered::NotGiven));
        assert!(here.asked_here && here.carries_message);
        assert_eq!(here.conversation, person_conversation("thread:a"));
        assert_eq!(payload, &asked.payload);
        let (ed_node, elsewhere, payload) = &tells[1];
        assert_eq!(ed_node, OTHER_ED_NODE);
        assert_eq!(elsewhere.reason, Some(NotRegistered::NotGiven));
        assert!(!elsewhere.asked_here && !elsewhere.carries_message);
        assert_eq!(elsewhere.conversation, person_conversation("thread:b"));
        assert_eq!(
            extract_text(payload).as_deref(),
            Some("registration_result: not_registered (not_given)")
        );
    }

    /// The answer could not be read (here, a model with no key): the registration ends `failed`,
    /// and the ED of its conversation gets the person's message to answer.
    #[tokio::test]
    async fn an_answer_the_model_cannot_read_ends_the_registration_failed() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        *rig.node.behavior.write().await = Some(keyless_model());
        let answer = person_message("thread:a", "Jane Secret", true);
        assert!(rig.take(answer.clone()).await.is_none());

        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION]
        );
        assert!(rig.kept().is_none());
        let tells = rig.sent.tells();
        assert_eq!(tells.len(), 1);
        let (_, result, payload) = &tells[0];
        assert_eq!(result.reason, Some(NotRegistered::Failed));
        assert!(result.asked_here && result.carries_message);
        assert_eq!(payload, &answer.payload);
    }

    /// The person gave their name: `ilk_register` registers them with it alone, no email asked
    /// (detail 8). What the turn did is its registration's answer, never the model's text; the
    /// registration closes with no cancel, and each ED that asked is told `registered`.
    #[tokio::test]
    async fn a_name_registers_the_person_and_every_ed_is_told() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        rig.take(door_request(OTHER_ED_ILK, OTHER_ED_NODE, "thread:b"))
            .await;
        let registration = rig.kept().expect("kept");

        // The model's one call, in the turn of the person's answer.
        let ctx = BehaviorContext::of(&person_message("thread:a", "Jane Secret", true));
        let out = rig
            .node
            .register_tool(&ctx)
            .call(json!({ "identity_candidate": { "name": "Jane Secret" } }))
            .await
            .expect("tool call");
        assert_eq!(out["status"], "ok", "{out}");
        assert_eq!(ctx.registration(), Some(out));
        let registered = rig.identity.payload(1);
        assert_eq!(registered["ilk_id"], TEST_ILK);
        assert_eq!(registered["tenant_id"], TEST_TENANT);
        assert_eq!(registered["identification"]["display_name"], "Jane Secret");
        assert!(registered["identification"]["email"].is_null());
        assert!(registered["identification"]["claimed_email"].is_null());

        rig.node.end_registered(TEST_ILK, &registration).await;
        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_REGISTER]
        );
        assert!(rig.kept().is_none());
        assert_eq!(
            rig.told(),
            [
                (
                    ED_NODE.to_string(),
                    fluxbee_ai_sdk::REGISTERED.to_string(),
                    None::<NotRegistered>
                ),
                (
                    OTHER_ED_NODE.to_string(),
                    fluxbee_ai_sdk::REGISTERED.to_string(),
                    None::<NotRegistered>
                ),
            ]
        );
        let tells = rig.sent.tells();
        assert!(tells[0].1.asked_here && !tells[1].1.asked_here);
        assert!(tells.iter().all(|(_, result, _)| !result.carries_message));
    }

    /// Detail 2's neighbor: the person writes in another conversation while being registered. By
    /// code, with no model: the registration ends not registered, its ED is told with no message
    /// of the person, and the message is given back, so its IO node sends it again and it reaches
    /// the node it named.
    #[tokio::test]
    async fn a_message_in_another_conversation_ends_the_registration_and_is_given_back() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        // No model at all: none is needed.
        *rig.node.behavior.write().await = None;

        let elsewhere = person_message("thread:z", "hello, a question for sales", true);
        assert!(given_back(rig.take(elsewhere).await));
        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION]
        );
        assert!(rig.kept().is_none());
        let tells = rig.sent.tells();
        assert_eq!(tells.len(), 1);
        let (ed_node, result, payload) = &tells[0];
        assert_eq!(ed_node, ED_NODE);
        assert_eq!(result.reason, Some(NotRegistered::WroteElsewhere));
        assert!(result.asked_here && !result.carries_message);
        assert_eq!(
            extract_text(payload).as_deref(),
            Some("registration_result: not_registered (wrote_elsewhere)")
        );
    }

    /// Detail 2: a message that reaches the frontdesk for a person it holds no registration of.
    /// One the router brought, for a registration that is over or lost, is given back, after
    /// identity is asked to cancel it, whatever identity answers. One nobody brought as a
    /// registering person's, or with no person, is refused for good.
    #[tokio::test]
    async fn a_message_with_no_registration_here_is_given_back_or_refused() {
        for answer in [
            IdentityAnswer::Registered,
            IdentityAnswer::Rejected("INVALID_REGISTRATION_STATUS"),
            IdentityAnswer::Unreachable,
        ] {
            let rig = RegistrationRig::new("registering", &[answer]).await;
            assert!(
                given_back(rig.take(person_message("thread:a", "hello", true)).await),
                "{answer:?}"
            );
            assert_eq!(rig.identity.actions(), [MSG_ILK_CANCEL_REGISTRATION]);
            assert_eq!(rig.identity.payload(0), json!({ "ilk_id": TEST_ILK }));
            assert!(rig.sent.tells().is_empty());
        }

        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        assert!(!given_back(
            rig.take(person_message("thread:a", "hello", false)).await
        ));
        let mut nobody = person_message("thread:a", "hello", true);
        nobody.meta.src_ilk = None;
        assert!(!given_back(rig.take(nobody).await));
        assert_eq!(rig.identity.calls(), 0);
        assert!(rig.sent.tells().is_empty());
    }

    /// Detail 3: the runtime says a message the frontdesk sent never reached its node. When it is
    /// a registration's question, nobody asked the person: the registration ends `never_asked`.
    /// A message of another conversation, or a result an ED never got, ends none.
    #[tokio::test]
    async fn a_lost_question_ends_the_registration_as_never_asked() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        let question = |thread_id: &str| Message {
            routing: Routing {
                src: NODE_UUID.to_string(),
                src_l2_name: None,
                dst: Destination::Unicast(IO_NODE.to_string()),
                ttl: 16,
                trace_id: "trace-question".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                dst_ilk: Some(TEST_ILK.to_string()),
                thread_id: Some(thread_id.to_string()),
                ..Meta::default()
            },
            payload: json!({ "type": "text", "content": "Shall I register you as Jane Secret?" }),
        };

        rig.node
            .on_lost(question("thread:other"), "not taken for an hour")
            .await;
        let mut a_result = question("thread:a");
        a_result.meta.msg = Some(REGISTRATION_RESULT_MSG.to_string());
        rig.node.on_lost(a_result, "NODE_NOT_FOUND").await;
        assert!(rig.kept().is_some());
        assert!(rig.sent.tells().is_empty());
        assert_eq!(rig.identity.actions(), [MSG_ILK_BEGIN_REGISTRATION]);

        let (logs, guard) = LogCapture::start();
        rig.node
            .on_lost(question("thread:a"), "not taken for an hour")
            .await;
        let text = logs.text();
        drop(guard);
        assert_no_personal_data(&text);
        assert!(text.contains("never reached the person"), "{text}");
        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_CANCEL_REGISTRATION]
        );
        assert!(rig.kept().is_none());
        assert_eq!(
            rig.told(),
            [(
                ED_NODE.to_string(),
                fluxbee_ai_sdk::NOT_REGISTERED.to_string(),
                Some(NotRegistered::NeverAsked)
            )]
        );
    }

    /// A handoff registers a person the frontdesk was asking their name: that registration ends
    /// registered too, and its ED is told.
    #[tokio::test]
    async fn a_handoff_ends_an_open_registration_as_registered() {
        let rig = RegistrationRig::new("temporary", &[IdentityAnswer::Registered]).await;
        rig.take(door_request(ED_ILK, ED_NODE, "thread:a")).await;
        let reply = structured_reply(&rig.node, structured_handoff(TEST_ILK, None)).await;
        assert_eq!(reply["success"], true, "{reply}");
        assert_eq!(
            rig.identity.actions(),
            [MSG_ILK_BEGIN_REGISTRATION, MSG_ILK_REGISTER]
        );
        assert!(rig.kept().is_none());
        assert_eq!(
            rig.told(),
            [(
                ED_NODE.to_string(),
                fluxbee_ai_sdk::REGISTERED.to_string(),
                None::<NotRegistered>
            )]
        );
    }

    /// A kept registration that does not read as one is deleted and taken as none: stored data is
    /// never migrated.
    #[tokio::test]
    async fn a_kept_registration_that_does_not_read_is_deleted() {
        let rig = RegistrationRig::new("registering", &[IdentityAnswer::Registered]).await;
        rig.state.0.lock().expect("thread state").insert(
            registration_key(TEST_ILK),
            json!({ "status": "collecting", "collected": { "name": "Ana" } }),
        );
        assert!(given_back(
            rig.take(person_message("thread:a", "hello", true)).await
        ));
        assert!(!rig
            .state
            .0
            .lock()
            .expect("thread state")
            .contains_key(&registration_key(TEST_ILK)));
        assert_eq!(rig.identity.actions(), [MSG_ILK_CANCEL_REGISTRATION]);
    }

    /// The language of a registration's question is the asking ED's default one, read from its
    /// person's document in the people folder, which the identity SHM names by its hash.
    #[test]
    fn an_eds_language_is_read_from_its_persons_document() {
        let dir =
            std::env::temp_dir().join(format!("frontdesk-people-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).expect("people dir");
        let mut ed = region_ilk(ED_ILK, TEST_TENANT);
        assert_eq!(ed_language_in(&dir, &ed), None, "the SHM names no document");
        ed.document_hash = Some("0123456789ABCDEF".to_string());
        assert_eq!(ed_language_in(&dir, &ed), None, "no such file");
        let file = dir.join(format!(
            "person-{}_0123456789abcdef.json",
            ED_ILK.trim_start_matches("ilk:")
        ));
        fs::write(&file, r#"{"personality": {"primary_language": " es "}}"#).expect("document");
        assert_eq!(ed_language_in(&dir, &ed).as_deref(), Some("es"));
        fs::write(&file, r#"{"personality": {"primary_language": " "}}"#).expect("document");
        assert_eq!(ed_language_in(&dir, &ed), None, "it names no language");
        fs::write(&file, "not json").expect("document");
        assert_eq!(ed_language_in(&dir, &ed), None);
        // A hash that is no file name reads nothing.
        ed.document_hash = Some("../0123456789abcdef".to_string());
        assert_eq!(ed_language_in(&dir, &ed), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
