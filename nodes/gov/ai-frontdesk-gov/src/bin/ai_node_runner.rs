use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fluxbee_ai_sdk::{
    ai_settings_at, build_model_user_content_parts, build_reply_message_runtime_src,
    build_text_response, control_request, create_function_calling_model, create_llm_client,
    extract_response_envelope, extract_text, installation_file_path, is_infrastructure_message,
    is_vault_secret_changed, note_infrastructure_message,
    resolve_model_input_from_payload_with_options, set_reply_act, AiAccount, AiNode, AiProvider,
    AiSdkError, AiSettings, AiSettingsSource, ControlRequest, FunctionCallingConfig,
    FunctionCallingRunner, FunctionRunInput, FunctionTool, FunctionToolDefinition,
    FunctionToolRegistry, HiveAiConfig, ImmediateConversationMemory, LanceDbThreadStateStore,
    Message, ModelInputOptions, ModelSettings, NodeRuntime, ProviderError, ProviderErrorKind,
    ResolvedModelInput, RuntimeConfig, RuntimeLoad, RuntimeLoadSnapshot, TenantSource,
    ThreadStateGetTool, ThreadStatePutTool, ThreadStateStore, ToolRunWatch, UsageRecorder,
    MSG_PING, MSG_STATUS, PROVIDER_FAILURE_TEXT,
};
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
    MSG_ILK_REGISTER,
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
const FRONTDESK_DEFAULT_SYSTEM_PROMPT: &str = r#"
You are SY.frontdesk.gov.

Goal:
- Collect required identity fields: name, email.
- Use thread_state_* to keep progress.
- On positive confirmation, call ilk_register and close.

State schema (data):
{
  "status": "collecting|awaiting_confirmation|completed|completed_error",
  "collected": {
    "name": null|string,
    "email": null|string,
    "phone": null|string,
    "company_name": null|string
  },
  "register_attempted": false,
  "register_error": null
}
- register_attempted is true only once a registration failed for good (status=completed_error).
- register_error keeps the last failed registration: {error_code,message}. On a case still awaiting_confirmation it means the last attempt could not be done at the time: the case is open, and that is not an error.

Mandatory flow:
1) On every user turn, call thread_state_get first.
2) Extract and merge any new values for name/email/phone/company_name.
3) If state changed, call thread_state_put immediately.
4) If any required field is missing, ask ONLY missing fields.
5) If all required fields are present and status is not completed/completed_error:
   - set status=awaiting_confirmation
   - call thread_state_put
   - show summary and ask confirmation.

Extraction rules:
- If message contains an email pattern, map it to email.
- If message mentions phone or celular, map it to phone when clear.
- If message mentions company/org/empresa, map it to company_name when clear.
- If only one field is missing, treat concise user answer as that field unless clearly contradictory.

Confirmation normalization (these words, or the same answer in the person's language):
- positive: yes,ok,confirm,confirmed,correct,right,agreed,sí,si,confirmo,correcto,así es,asi es,de acuerdo,dale
- negative: no,wrong,incorrect,change,fix,there is an error,incorrecto,corregir,hay error

STRICT NO-LOOP RULE (at most one ilk_register call per turn: the tool itself already retries a transient failure for a few seconds):
- If status==awaiting_confirmation and user is positive:
  a) Call ilk_register once with identity_candidate {name,email,phone,company_name}
  b) If tool returns status=ok:
     - set status=completed
     - call thread_state_put
     - send final success message
     - stop (do not ask confirmation again)
  c) If tool returns status=error and retryable=true (it could not be done right now):
     - keep status=awaiting_confirmation
     - set register_attempted=false
     - set register_error={error_code,message}
     - call thread_state_put
     - tell the user the registration could not be done right now, and that confirming again later retries it
     - stop (do not call ilk_register again in this turn)
  d) If tool returns status=error and retryable=false:
     - set status=completed_error
     - set register_attempted=true
     - set register_error={error_code,message}
     - call thread_state_put
     - send final error summary
     - stop (do not ask confirmation again)
- A later turn's positive confirmation of a case still awaiting_confirmation calls ilk_register again: that is how a registration that could not be done right now is retried.
- If status==awaiting_confirmation, register_error is set and the user is not confirming:
  - say the last attempt could not be done at the time, show the summary and ask them to confirm to try again
  - do not present it as an error

- If status==completed_error:
  - send final error summary from register_error
  - stop (do not ask confirmation again)

- If status==awaiting_confirmation and user is negative:
  - set status=collecting, register_error=null
  - call thread_state_put
  - ask which field to correct.

ANTI-REASK RULE:
- If thread_state already contains a non-empty value for a required field, do not ask for that field again unless the user is explicitly correcting it.
- If the user says they already provided the data, inspect thread_state and current turn extraction before asking for missing fields again.
- If all required fields are already present in thread_state, never ask for the data again; move to confirmation or registration as appropriate.

ANTI-RECONFIRM RULE:
- If status==awaiting_confirmation and the user reply is positive, do not restate the collected data and do not ask for confirmation again; call ilk_register immediately.
- If ilk_register already ran in the current turn, stop after its message.

The person registered is always the one of this conversation: never name an ILK.
Answer in the language the person writes in, and keep replies short.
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
/// SY.storage, SY.identity and SY.cognition do (FINDINGS A-26, A-141).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VaultWait {
    /// At boot: retry transport failures for up to `VAULT_BOOT_WAIT`.
    UntilReachable,
    /// After boot (a turn, a VAULT_SECRET_CHANGED, a CONFIG_SET): the vault is up, ask once.
    Once,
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

/// Three reads again, after 50 ms, 200 ms and 500 ms: past a rebuild of the whole region, which
/// holds a reader past its 5 ms while SY.identity writes it (at its start, and on a delete, restore
/// or purge), and past its creation again at a start with other limits. A region that cannot be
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
    email: String,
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
    /// `REGISTER_DEADLINE` (FINDINGS A-303). `None` on the conversational path, where the tool
    /// reads it.
    case_tenant: Option<String>,
    /// The email an IO node vouched for in a handoff of this case
    /// (docs/control-path-hardening-v1.md §7). `None` on the conversational path, where the tool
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
    /// Where the conversation's turn keeps the answer of its registration attempt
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
/// so the frontdesk answers before the IO node gives up, both on a handoff and in a conversation.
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
    /// Whether a tool has run in this message's tool loop (`ToolRunWatch`): a failure after that
    /// is never answered as retryable, since sending the message again would run the tool again.
    tool_ran: AtomicBool,
    /// The answer of the registration `ilk_register` attempted in this message's tool loop, if it
    /// attempted one: the `ILK_REGISTER` it sent, or the tenant of the case it could not read
    /// (FINDINGS A-303). The turn's result comes from its own attempt, and a later call in the
    /// turn gets it again instead of attempting another (FINDINGS A-216).
    register_answer: RegisterAnswerSlot,
}

/// Where a conversation's turn keeps the answer of its one registration attempt.
type RegisterAnswerSlot = Arc<std::sync::Mutex<Option<Value>>>;

impl BehaviorContext {
    /// The failure of this message's registration when it is one that may pass (`retryable`);
    /// `None` when none was sent, it registered, or it failed for good.
    fn register_failed_for_now(&self) -> Option<FrontdeskRegisterErrorState> {
        let answer = self.register_answer.lock().ok()?.clone()?;
        let failed_for_now = answer.get("status").and_then(Value::as_str) == Some("error")
            && answer.get("retryable").and_then(Value::as_bool) == Some(true);
        failed_for_now.then(|| FrontdeskRegisterErrorState {
            error_code: answer
                .get("error_code")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            message: answer
                .get("message")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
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

impl FrontdeskThreadState {
    /// Whether the case's last registration failed for a reason that may pass
    /// (`identity_error_is_transient`).
    fn failed_for_now(&self) -> bool {
        self.register_error
            .as_ref()
            .and_then(|error| error.error_code.as_deref())
            .is_some_and(identity_error_is_transient)
    }

    /// A case closed as `completed_error` on a failure that may pass waits for the person's
    /// confirmation again, which retries it (FINDINGS A-216). Returns whether it was reopened.
    fn reopen_failed_for_now(&mut self) -> bool {
        if self.status.as_deref() != Some("completed_error") || !self.failed_for_now() {
            return false;
        }
        self.status = Some("awaiting_confirmation".to_string());
        self.register_attempted = false;
        true
    }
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
        let behavior_ctx = BehaviorContext {
            thread_id: extract_thread_id(&msg),
            src_ilk: extract_src_ilk(&msg),
            trace_id: Some(msg.routing.trace_id.clone()),
            tool_ran: AtomicBool::new(false),
            register_answer: RegisterAnswerSlot::default(),
        };
        // The human-registration flow has TWO methods, distinguished by the METHOD (not by being a
        // human): the "auto" method arrives as a structured JSON `frontdesk_handoff` and runs
        // DETERMINISTICALLY (ILK_REGISTER, no LLM); the conversational method is a human chatting so
        // the frontdesk's LLM collects the data. The deterministic method must run even when the node
        // has no behavior configured — a Cloud register_human cannot depend on an LLM being set up —
        // so it is handled HERE, BEFORE the Configured/behavior gate that guards the LLM path.
        if msg.meta.msg_type.eq_ignore_ascii_case("user") {
            if let Some(handoff) = parse_frontdesk_handoff(msg.meta.msg.as_deref(), &msg.payload) {
                tracing::info!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    operation = %handoff.operation,
                    "frontdesk: structured handoff → deterministic path (no LLM required)"
                );
                return Ok(Some(
                    self.handle_frontdesk_handoff(&msg, &behavior_ctx, handoff)
                        .await?,
                ));
            }
            // A case of the root tenant can never be registered (nobody registers there), so the
            // conversation does not start: the answer is final and needs neither the LLM nor
            // SY.identity.
            if let Some(result) = self.root_tenant_case_result(&behavior_ctx) {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    src_ilk = ?behavior_ctx.src_ilk,
                    error_code = TENANT_ROOT_NOT_REGISTRABLE,
                    "frontdesk: a case of the root tenant (ilk NOT registered, stays temporary)"
                );
                return Ok(Some(build_frontdesk_result_reply(&msg, result)?));
            }
        }
        // Everything past here is the conversational/LLM method, which DOES require the node
        // Configured (a behavior/LLM) and a thread_id to track the data-collection dialogue.
        if msg.meta.msg_type.eq_ignore_ascii_case("user") {
            let state = self.control_plane.read().await.current_state;
            if state != NodeLifecycleState::Configured {
                let payload = node_not_configured_payload(state);
                return Ok(Some(build_reply_message_runtime_src(&msg, payload)));
            }
            if extract_thread_id(&msg).is_none() {
                let payload = invalid_payload_missing_thread_id();
                return Ok(Some(build_reply_message_runtime_src(&msg, payload)));
            }
            // A message that claims to be a handoff (its mark, or its payload type) but is none
            // fell through to the conversational path. Surface it loudly, else a producer that
            // forgot the mark or got the shape wrong would be chatted at instead of registered.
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
                    "frontdesk: not a handoff (it needs meta.msg frontdesk_handoff and the handoff shape) → conversational path"
                );
            }
            let src_ilk_source = src_ilk_source(&msg);
            if behavior_ctx.src_ilk.is_none() {
                tracing::warn!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    src_ilk_source = src_ilk_source,
                    "missing src_ilk in incoming user message"
                );
            } else {
                tracing::debug!(
                    node_name = %self.node_name,
                    trace_id = %msg.routing.trace_id,
                    src_ilk_source = src_ilk_source,
                    "resolved src_ilk in incoming user message"
                );
            }
        }

        let behavior = self.behavior.read().await.clone();
        let Some(behavior) = behavior else {
            let payload = node_runtime_not_ready_payload();
            return Ok(Some(build_reply_message_runtime_src(&msg, payload)));
        };

        let (input, resolved_user_input): (String, Option<ResolvedModelInput>) = if msg
            .meta
            .msg_type
            .eq_ignore_ascii_case("user")
        {
            let options = ModelInputOptions {
                multimodal: matches!(&behavior, NodeBehavior::OpenAiChat(openai) if openai.multimodal),
                ..ModelInputOptions::default()
            };
            match resolve_model_input_from_payload_with_options(&msg.payload, &options).await {
                Ok(value) => (value.prompt_text.clone(), Some(value)),
                Err(err) => {
                    return Ok(Some(build_reply_message_runtime_src(
                        &msg,
                        err.to_error_payload(),
                    )))
                }
            }
        } else {
            (extract_text(&msg.payload).unwrap_or_default(), None)
        };
        if msg.meta.msg_type.eq_ignore_ascii_case("user") {
            // No text preview and no sender id: the messages a frontdesk receives are the person's
            // own identity data (name, email, phone).
            tracing::info!(
                node_name = %self.node_name,
                trace_id = %msg.routing.trace_id,
                src_ilk = ?behavior_ctx.src_ilk,
                sender_kind = ?incoming_sender_kind(&msg),
                thread_id = ?behavior_ctx.thread_id,
                input_len = input.len(),
                "incoming user message"
            );
        }
        // A case closed on a failure that may pass is open again before the model reads it.
        let prior_frontdesk_state = if msg.meta.msg_type.eq_ignore_ascii_case("user") {
            Some(self.load_open_frontdesk_thread_state(&behavior_ctx).await?)
        } else {
            None
        };
        let output = match &behavior {
            NodeBehavior::Echo => format!("Echo: {input}"),
            NodeBehavior::OpenAiChat(openai) => {
                let input_parts = if openai.multimodal {
                    if let Some(resolved) = resolved_user_input.as_ref() {
                        match build_model_user_content_parts(resolved).await {
                            Ok(parts) => Some(parts),
                            Err(err) => {
                                tracing::warn!(
                                    node_name = %self.node_name,
                                    trace_id = %msg.routing.trace_id,
                                    error = %err,
                                    "failed to build structured user input parts; replying with canonical attachment error payload"
                                );
                                return Ok(Some(build_reply_message_runtime_src(
                                    &msg,
                                    err.to_error_payload(),
                                )));
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                match self
                    .run_ai_chat(openai, input, input_parts, &behavior_ctx)
                    .await
                {
                    Ok(output) => output,
                    Err(err) => {
                        let attachment_summary =
                            attachment_summary_for_observability(resolved_user_input.as_ref());
                        let provider = provider_error_of(&err);
                        // A sender with a response envelope is a program that reads the object it
                        // asked for; one whose envelope is not valid is one too.
                        let has_envelope =
                            !matches!(extract_response_envelope(&msg.meta), Ok(None));
                        let (payload, reply) = ai_chat_failure_reply(
                            &err,
                            has_envelope,
                            behavior_ctx.tool_ran.load(Ordering::Relaxed),
                        );
                        tracing::warn!(
                            node_name = %self.node_name,
                            trace_id = %msg.routing.trace_id,
                            model = %openai.model,
                            provider_status = ?provider.map(|provider| provider.status),
                            provider_param = ?provider.and_then(|provider| provider.param.as_deref()),
                            provider_request_id = ?provider.and_then(|provider| provider.request_id.as_deref()),
                            attachment_count = attachment_summary.count,
                            attachment_total_bytes = attachment_summary.total_bytes,
                            attachment_mimes = ?attachment_summary.mimes,
                            reply,
                            error = %err,
                            "AI runtime request failed"
                        );
                        return Ok(Some(build_reply_message_runtime_src(&msg, payload)));
                    }
                }
            }
        };

        if msg.meta.msg_type.eq_ignore_ascii_case("user") {
            let payload = self
                .build_frontdesk_result_for_conversation(
                    &behavior_ctx,
                    output,
                    prior_frontdesk_state.flatten(),
                )
                .await?;
            return Ok(Some(build_frontdesk_result_reply(&msg, payload)?));
        }

        let payload = build_text_response(output)?;
        Ok(Some(build_reply_message_runtime_src(&msg, payload)))
    }
}

impl GenericAiNode {
    async fn run_ai_chat(
        &self,
        openai: &OpenAiChatRuntime,
        input: String,
        input_parts: Option<Vec<fluxbee_ai_sdk::ModelContentPart>>,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<String> {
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
        let tool_registry = self.build_tool_registry(ctx)?;
        if !tool_registry.definitions().is_empty() {
            let model = create_function_calling_model(
                openai.provider,
                api_key,
                openai.base_url.clone(),
                openai.model.clone(),
                openai.instructions.clone(),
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
            let watched = ToolRunWatch::new(model.as_ref(), &ctx.tool_ran);
            let result = runner
                .run_with_input(&watched, &tool_registry, run_input)
                .await?;
            if let Some(text) = result.final_assistant_text {
                self.persist_immediate_turn(openai, ctx, &input, &text)
                    .await;
                return Ok(text);
            }
        }

        let current_user_input = input.clone();
        let req = fluxbee_ai_sdk::llm::LlmRequest {
            model: openai.model.clone(),
            system: openai.instructions.clone(),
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

    fn build_tool_registry(
        &self,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<FunctionToolRegistry> {
        let mut registry = FunctionToolRegistry::new();
        self.register_common_tools(&mut registry, ctx)?;
        self.register_gov_tools(&mut registry, ctx)?;
        Ok(registry)
    }

    fn register_common_tools(
        &self,
        registry: &mut FunctionToolRegistry,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<()> {
        // The case's state, bound to the sender's src_ilk (thread_id is conversational metadata
        // only); immediate memory is the runner's short-horizon context. The frontdesk's tools are
        // its own (agent-tools-v1 T10): read and save, never delete. A registered case ends saved
        // as status=completed, and the turn's result is read back from it
        // (`build_frontdesk_result_for_conversation`): a deleted one would read as a conversation
        // that registered nobody. Only the deterministic handoff deletes a case, in code.
        if let (Some(store), Some(src_ilk)) = (&self.thread_state_store, &ctx.src_ilk) {
            registry.register(Arc::new(ThreadStateGetTool::new(
                store.clone(),
                src_ilk.clone(),
            )))?;
            registry.register(Arc::new(ThreadStatePutTool::new(
                store.clone(),
                src_ilk.clone(),
            )))?;
        }
        Ok(())
    }

    fn register_gov_tools(
        &self,
        registry: &mut FunctionToolRegistry,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<()> {
        // Conversational: the tenant is only the ILK's (the thread state is the LLM's to write),
        // read by the tool. The email the person types is a claim; one an earlier handoff vouched
        // for comes from the case's own record (`read_vouched_email`). The turn keeps its
        // registration's answer: the turn's result, and one ILK_REGISTER per turn.
        let tool = IlkRegisterTool {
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
        };
        registry.register(Arc::new(tool))?;
        Ok(())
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

    /// The case's state, a case closed on a failure that may pass reopened and saved so first
    /// (`reopen_failed_for_now`): the conversation reads it at the start of a turn and again for
    /// its result, after the model wrote it.
    async fn load_open_frontdesk_thread_state(
        &self,
        ctx: &BehaviorContext,
    ) -> fluxbee_ai_sdk::Result<Option<FrontdeskThreadState>> {
        let Some(mut state) = self.load_frontdesk_thread_state(ctx).await? else {
            return Ok(None);
        };
        if state.reopen_failed_for_now() {
            tracing::info!(
                node_name = %self.node_name,
                src_ilk = ?ctx.src_ilk,
                error_code = ?state
                    .register_error
                    .as_ref()
                    .and_then(|error| error.error_code.as_deref()),
                "frontdesk: a case closed on a transient registration failure is reopened: the next confirmation retries it"
            );
            self.store_frontdesk_thread_state(ctx, &state).await?;
        }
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

    /// The case's tenant pays for a conversation's calls (docs/router-stream-v1.md §7.3); the root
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

    /// The final answer to a case of the root tenant, where nobody registers. `None` for any other
    /// case, including one whose tenant cannot be read (its registration answers that).
    fn root_tenant_case_result(&self, ctx: &BehaviorContext) -> Option<FrontdeskResultPayload> {
        match case_tenant_of(&self.ilk_tenant, ctx.src_ilk.as_deref(), None) {
            Err(TENANT_ROOT_NOT_REGISTRABLE) => {
                Some(build_frontdesk_result_from_register_response(
                    &case_tenant_error_payload(TENANT_ROOT_NOT_REGISTRABLE),
                    ctx.src_ilk.clone(),
                ))
            }
            _ => None,
        }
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
        // an email, or the conversation) still registers it as vouched. An email from the thread
        // state, which the LLM writes, stays the person's claim.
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
        } else {
            result.tenant_id.get_or_insert_with(|| tenant_id.clone());
            // A failure that may pass, which the tool already retried, leaves the case open: the
            // handoff sent again, or the person's confirmation in a conversation, retries it
            // (FINDINGS A-216). Any other failure closes it.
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

    async fn build_frontdesk_result_for_conversation(
        &self,
        ctx: &BehaviorContext,
        human_message: String,
        prior_state: Option<FrontdeskThreadState>,
    ) -> fluxbee_ai_sdk::Result<FrontdeskResultPayload> {
        // A model that closed the case on a failure that may pass leaves it open all the same.
        let after_state = self.load_open_frontdesk_thread_state(ctx).await?;
        // The turn's result is its own attempt's (FINDINGS A-216). The turn whose ilk_register
        // failed for a reason that may pass answers IDENTITY_UNAVAILABLE, and its case waits for
        // the person's confirmation with that failure saved, whatever the model saved: the model
        // reads it there on the next turn. A later turn of the case only awaits the confirmation,
        // and answers as any case that does: no error, so the IO node shows none once SY.identity
        // is back.
        if let Some(error) = ctx.register_failed_for_now() {
            let mut payload =
                frontdesk_result_payload("error", "IDENTITY_UNAVAILABLE", human_message);
            payload.ilk_id = ctx.src_ilk.clone();
            payload.registration_status = Some("temporary".to_string());
            payload.error_code = error.error_code.clone();
            payload.error_detail = error.message.clone();
            match after_state {
                Some(mut state) => {
                    payload.tenant_id = state.tenant_id.clone();
                    state.status = Some("awaiting_confirmation".to_string());
                    state.register_attempted = false;
                    state.register_error = Some(error);
                    self.store_frontdesk_thread_state(ctx, &state).await?;
                }
                None => payload.tenant_id = prior_state.and_then(|state| state.tenant_id),
            }
            return Ok(payload);
        }
        if let Some(state) = after_state {
            if state.status.as_deref() == Some("completed") {
                let mut payload = frontdesk_result_payload("ok", "ALREADY_COMPLETE", human_message);
                payload.ilk_id = ctx.src_ilk.clone();
                payload.tenant_id = state.tenant_id.clone();
                payload.registration_status = state
                    .registration_status
                    .clone()
                    .or(Some("complete".to_string()));
                return Ok(payload);
            }
            if state.status.as_deref() == Some("completed_error") {
                let mut payload =
                    frontdesk_result_payload("error", "REGISTER_FAILED", human_message);
                payload.ilk_id = ctx.src_ilk.clone();
                payload.tenant_id = state.tenant_id.clone();
                payload.registration_status = state.registration_status.clone();
                payload.error_code = state
                    .register_error
                    .as_ref()
                    .and_then(|error| error.error_code.clone());
                payload.error_detail = state
                    .register_error
                    .as_ref()
                    .and_then(|error| error.message.clone());
                return Ok(payload);
            }

            let missing_fields = frontdesk_missing_fields(
                state.collected.name.as_deref(),
                state.collected.email.as_deref(),
            );
            let mut payload =
                frontdesk_result_payload("needs_input", "MISSING_REQUIRED_FIELDS", human_message);
            payload.missing_fields = missing_fields;
            payload.ilk_id = ctx.src_ilk.clone();
            payload.tenant_id = state.tenant_id.clone();
            payload.registration_status = state
                .registration_status
                .clone()
                .or(Some("temporary".to_string()));
            return Ok(payload);
        }

        // No thread_state was written this turn: the LLM chatted (greeting / asked for a field) but
        // NO registration happened. Report the TRUTH — a non-terminal in-conversation turn — NOT a
        // phantom REGISTERED. A genuine success persists status="completed" (prompt: put, not delete)
        // and is caught by the Some(state)=="completed" branch above, so None here unambiguously
        // means "no registration this turn". frontdesk_structured_response_payload maps any non-"ok"
        // status to success:false, so no consumer can read this as a completed registration.
        let mut payload = frontdesk_result_payload("needs_input", "IN_CONVERSATION", human_message);
        payload.ilk_id = ctx.src_ilk.clone();
        payload.tenant_id = prior_state.and_then(|state| state.tenant_id);
        payload.registration_status = Some("temporary".to_string());
        Ok(payload)
    }

    async fn resolve_ai_api_key(&self, provider: AiProvider) -> Option<String> {
        self.resolve_ai_api_key_with_source(provider, VaultWait::Once)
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
    /// FLUXBEE_NODE_TENANT_ID like AI.* / IO.* dynamic spawns). At boot the lookup waits for a
    /// vault that does not answer yet (`wait`).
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
        let tenant = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let timeout = Duration::from_secs(5);
        let result = match wait {
            VaultWait::UntilReachable => {
                vault
                    .resolve_resource_awaiting_vault(
                        provider.resource_type(),
                        tenant,
                        timeout,
                        fluxbee_sdk::VAULT_BOOT_WAIT,
                        &self.node_name,
                    )
                    .await
            }
            VaultWait::Once => {
                vault
                    .resolve_resource(provider.resource_type(), tenant, timeout)
                    .await
            }
        };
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
            description: "Register the person of this conversation (its temporary ILK) in SY.identity. The person's ILK and the organization (tenant) come with the case: never name an ILK, and never ask for an organization. A failure that may pass is already retried for a few seconds; an error's `retryable` says whether a later confirmation can still retry it."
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
                        "required": ["name", "email"],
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
        // nothing is sent. A call that sent nothing (a candidate without its name or email, a
        // case without its ILK or with no tenant to register into) leaves the turn its
        // registration; one whose case's tenant could not be read for now (FINDINGS A-303) is
        // the turn's attempt, as an ILK_REGISTER that failed for a reason that may pass.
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
    /// in a conversation, the one read from the identity SHM here, read again while it cannot be
    /// read (`case_tenant_to_register`).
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

        if args.identity_candidate.name.trim().is_empty()
            || args.identity_candidate.email.trim().is_empty()
        {
            return Ok(json!({
                "status": "error",
                "error_code": "invalid_identity_candidate",
                "message": "identity_candidate.name and identity_candidate.email are required",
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
                    // The turn's attempt, as an ILK_REGISTER that failed for a reason that may
                    // pass: the turn answers it, and a later call in the turn gets it again.
                    self.keep_turn_answer(&answer);
                } else {
                    tracing::warn!(
                        op = "ilk_register",
                        src_ilk = %src_ilk,
                        error_code,
                        "no tenant to register the case into: ILK_REGISTER not sent, no tenant created"
                    );
                }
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
    /// conversation's turn.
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
/// registered in the tenant merges. The candidate's email, when it is another one, is what the
/// person typed: it goes in `claimed_email`, which SY.identity stores and shows but never keys on
/// or merges, so the answer is the same whether or not that email is known.
fn person_identification(
    candidate: IlkRegisterIdentityCandidate,
    vouched_email: Option<&str>,
) -> Value {
    let claimed_email = Some(candidate.email).filter(|typed| {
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
        runtime_load: RuntimeLoad::new(),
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

fn node_not_configured_payload(state: NodeLifecycleState) -> Value {
    json!({
        "type": "error",
        "code": "node_not_configured",
        "message": "AI node is not configured yet. Retry later.",
        "retryable": true,
        "details": {
            "state": state.as_str()
        }
    })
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

fn node_runtime_not_ready_payload() -> Value {
    json!({
        "type": "error",
        "code": "node_runtime_not_ready",
        "message": "AI node runtime is not ready to process user messages yet.",
        "retryable": true
    })
}

fn missing_ai_api_key_payload(provider: AiProvider) -> Value {
    json!({
        "type": "error",
        "code": "missing_ai_api_key",
        "message": format!("Missing AI API key in SY.vault resource_type={provider}."),
        "retryable": true
    })
}

/// The reply to a message whose AI run failed, and which one it is, for the log, as in ai.generic:
/// when the provider gave no answer (`is_provider_failure`), the person gets
/// `PROVIDER_FAILURE_TEXT` as the frontdesk's text (FINDINGS A-184), and a response envelope's
/// sender, io.api or SY.cloud, the error payload it reads, whose `reply` is that text. The
/// frontdesk takes no WF menu. Any other failure is the error payload
/// (`ai_chat_failure_payload`).
fn ai_chat_failure_reply(
    err: &fluxbee_ai_sdk::errors::AiSdkError,
    has_envelope: bool,
    tool_ran: bool,
) -> (Value, &'static str) {
    if err.is_provider_failure() && !has_envelope {
        match build_text_response(PROVIDER_FAILURE_TEXT) {
            Ok(payload) => return (payload, "provider_failure_text"),
            Err(build_err) => tracing::warn!(
                error = %build_err,
                "the provider-failure text could not be built; replying with the error payload"
            ),
        }
    }
    (ai_chat_failure_payload(err, tool_ran), "error_payload")
}

/// The provider's error status in `err`, if that is what it is.
fn provider_error_of(err: &fluxbee_ai_sdk::errors::AiSdkError) -> Option<&ProviderError> {
    match err {
        fluxbee_ai_sdk::errors::AiSdkError::Provider(provider) => Some(provider),
        _ => None,
    }
}

/// What the sender gets for a failed AI run. Once a tool has run, no failure is `retryable`
/// (`provider_timeout` on a later turn included): sending the same message again would run that
/// tool again.
fn ai_chat_failure_payload(err: &fluxbee_ai_sdk::errors::AiSdkError, tool_ran: bool) -> Value {
    let mut payload = ai_runtime_error_payload(err);
    if tool_ran {
        payload["retryable"] = Value::Bool(false);
    }
    payload
}

fn ai_runtime_error_payload(err: &fluxbee_ai_sdk::errors::AiSdkError) -> Value {
    let mut payload = match err {
        fluxbee_ai_sdk::errors::AiSdkError::Http(http_err)
            if http_err.is_timeout() || http_err.is_connect() =>
        {
            json!({
                "type": "error",
                "code": "provider_unreachable",
                "message": "The AI provider is temporarily unreachable. Please retry shortly.",
                "retryable": true
            })
        }
        fluxbee_ai_sdk::errors::AiSdkError::Timeout(_)
        | fluxbee_ai_sdk::errors::AiSdkError::RecoverableExhausted(_) => json!({
            "type": "error",
            "code": "provider_timeout",
            "message": "The AI provider did not respond in time. Please retry.",
            "retryable": true
        }),
        // Either provider, with ai.generic's code: the answer was billed and cut, so the same
        // request gets the same cut. The frontdesk's token limit is baked, so there is nothing to
        // raise.
        _ if err.is_truncated_answer() => json!({
            "type": "error",
            "code": "provider_output_truncated",
            "message": "The AI's answer hit its token limit and was cut.",
            "retryable": false
        }),
        fluxbee_ai_sdk::errors::AiSdkError::Provider(provider) => provider_error_payload(provider),
        fluxbee_ai_sdk::errors::AiSdkError::Refused { .. } => json!({
            "type": "error",
            "code": "provider_refused",
            "message": "The AI model declined to answer.",
            "retryable": false
        }),
        fluxbee_ai_sdk::errors::AiSdkError::NoAnswer { .. } => json!({
            "type": "error",
            "code": "provider_no_answer",
            "message": "The AI provider answered with no text.",
            "retryable": false
        }),
        fluxbee_ai_sdk::errors::AiSdkError::MissingKey { provider, .. } => {
            missing_ai_api_key_payload(*provider)
        }
        fluxbee_ai_sdk::errors::AiSdkError::Protocol(_) => json!({
            "type": "error",
            "code": "provider_error",
            "message": "The AI provider returned an unexpected error.",
            "retryable": false
        }),
        other => json!({
            "type": "error",
            "code": "ai_runtime_error",
            "message": format!("AI runtime failure: {}", trim_chars(&other.to_string(), 220)),
            "retryable": other.is_recoverable()
        }),
    };
    // A provider failure's payload also carries the text for the person, wherever it goes: a WF
    // catches an agent's error and can send it, `event.payload.reply` (FINDINGS A-184).
    if err.is_provider_failure() {
        payload["reply"] = json!(PROVIDER_FAILURE_TEXT);
    }
    payload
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

/// The error payload of a provider's error status, by its kind, as in ai.generic (FINDINGS A-184:
/// the SDK's typed error, where this read the error's text). An attachment the provider refused,
/// by the field its 400 names, is its own.
fn provider_error_payload(err: &ProviderError) -> Value {
    let detail = trim_chars(&err.message, 280);
    if err.kind() == ProviderErrorKind::InvalidRequest
        && err.param.as_deref().is_some_and(is_openai_attachment_param)
    {
        return json!({
            "type": "error",
            "code": "provider_attachment_invalid_request",
            "message": "The AI provider rejected one or more attached files for the current model/provider.",
            "retryable": false,
            "provider_status": err.status,
            "provider_detail": detail
        });
    }
    let (code, retryable, message) = match err.kind() {
        ProviderErrorKind::InvalidRequest => (
            "provider_invalid_request",
            false,
            "The request is not valid for the AI provider.",
        ),
        ProviderErrorKind::Auth => (
            "provider_auth_error",
            false,
            "AI provider authentication failed. Check configured credentials.",
        ),
        ProviderErrorKind::Timeout => (
            "provider_timeout",
            true,
            "The AI provider timed out while processing the request.",
        ),
        ProviderErrorKind::RateLimited => (
            "provider_rate_limited",
            true,
            "The AI provider is rate limiting requests. Retry shortly.",
        ),
        ProviderErrorKind::Unavailable => (
            "provider_unavailable",
            true,
            "The AI provider is temporarily unavailable.",
        ),
        ProviderErrorKind::Other => (
            "provider_error",
            true,
            "The AI provider returned an error while processing the request.",
        ),
    };
    json!({
        "type": "error",
        "code": code,
        "message": message,
        "retryable": retryable,
        "provider_status": err.status,
        "provider_detail": detail
    })
}

#[derive(Debug, Default)]
struct AttachmentObservabilitySummary {
    count: usize,
    total_bytes: u64,
    mimes: Vec<String>,
}

fn attachment_summary_for_observability(
    resolved_user_input: Option<&ResolvedModelInput>,
) -> AttachmentObservabilitySummary {
    let Some(input) = resolved_user_input else {
        return AttachmentObservabilitySummary::default();
    };
    let count = input.attachments.len();
    let total_bytes = input
        .attachments
        .iter()
        .map(|attachment| attachment.blob_ref.size)
        .sum();
    let mimes = input
        .attachments
        .iter()
        .map(|attachment| attachment.blob_ref.mime.clone())
        .collect::<Vec<_>>();
    AttachmentObservabilitySummary {
        count,
        total_bytes,
        mimes,
    }
}

fn is_openai_attachment_param(param: &str) -> bool {
    let param = param.trim();
    param.contains(".file_data")
        || param.contains(".file_id")
        || param.contains(".file_url")
        || param.contains(".image_url")
        || param.contains(".content")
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

fn invalid_payload_missing_thread_id() -> Value {
    json!({
        "type": "error",
        "code": "invalid_payload",
        "message": "Missing required thread_id for user message.",
        "retryable": false
    })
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

fn src_ilk_source(msg: &Message) -> &'static str {
    if msg
        .meta
        .src_ilk
        .as_deref()
        .map(str::trim)
        .is_some_and(|v| !v.is_empty())
    {
        return "meta";
    }
    "missing"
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
    use fluxbee_ai_sdk::{Destination, Meta, Routing};
    use gov_common::frontdesk_contract::FRONTDESK_RESULT_PAYLOAD_TYPE;
    use std::fs;
    use std::sync::Arc;
    use std::sync::{Mutex, OnceLock};
    use tokio::sync::RwLock;

    fn env_lock() -> &'static Mutex<()> {
        static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        ENV_LOCK.get_or_init(|| Mutex::new(()))
    }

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
    /// restarts the whole hive at once), and the LLM path opens when it does. After boot a lookup
    /// asks once, and a vault that does not answer leaves the gate closed.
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

        let vault = async {
            let list = harness
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("the list");
            harness.inject(vault_unreachable(&list)).await.unwrap();
        };
        let (resolved, ()) = tokio::join!(node.refresh_ai_gate(VaultWait::Once), vault);
        assert!(!resolved);
        assert_eq!(
            node.control_plane.read().await.current_state,
            NodeLifecycleState::Unconfigured
        );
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

    /// The frontdesk's tools are its own (agent-tools-v1 T10): it reads and saves its case and
    /// registers it, and never deletes it. A registered case ends saved as `completed`, which the
    /// turn's result is read from.
    #[tokio::test]
    async fn the_frontdesk_reads_and_saves_its_case_but_never_deletes_it() {
        let (node, _state) = test_node_with_state();
        let ctx = BehaviorContext {
            src_ilk: Some(TEST_ILK.to_string()),
            ..BehaviorContext::default()
        };
        let definitions = node
            .build_tool_registry(&ctx)
            .expect("registry")
            .definitions();
        let names = definitions
            .iter()
            .map(|definition| definition.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["ilk_register", "thread_state_get", "thread_state_put"]
        );
        for definition in &definitions {
            assert!(
                !definition.description.contains("thread_state_delete"),
                "{}",
                definition.name
            );
        }
        assert!(!FRONTDESK_DEFAULT_SYSTEM_PROMPT.contains("delete"));
    }

    /// As in ai.generic: without a key, the person gets the fixed text, never a fatal error; io.api
    /// and SY.cloud, whose messages carry a response envelope, get `missing_ai_api_key` (FINDINGS
    /// A-184).
    #[tokio::test]
    #[allow(clippy::await_holding_lock)] // the env lock spans the whole test, awaits included
    async fn ai_chat_missing_api_key_answers_the_fixed_text_instead_of_fatal() {
        let _guard = env_lock().lock().expect("env lock");
        std::env::remove_var("OPENAI_API_KEY_MISSING_FOR_TEST");
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }
        {
            let mut behavior = node.behavior.write().await;
            *behavior = Some(NodeBehavior::OpenAiChat(OpenAiChatRuntime {
                provider: AiProvider::OpenAi,
                model: "gpt-4.1-mini".to_string(),
                instructions: Some("Test instructions".to_string()),
                model_settings: ModelSettings::default(),
                base_url: None,
                immediate_memory: ImmediateMemorySection::default(),
                multimodal: false,
            }));
        }

        let msg = sample_user_request_with_context(
            json!({ "thread_id": "sim-thread-1" }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        let response = node
            .on_message(msg)
            .await
            .expect("on_message should not fail fatally")
            .expect("response should be present");
        assert_eq!(response.payload["type"], json!("text"));
        assert_eq!(response.payload["content"], json!(PROVIDER_FAILURE_TEXT));

        let msg = sample_user_request_with_context(
            json!({
                "thread_id": "sim-thread-1",
                "response_envelope": producer_contract()
            }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        let response = node
            .on_message(msg)
            .await
            .expect("on_message should not fail fatally")
            .expect("response should be present");
        assert_eq!(
            response.payload.get("code").and_then(Value::as_str),
            Some("missing_ai_api_key")
        );
        assert_eq!(
            response.payload.get("retryable").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(response.payload["reply"], json!(PROVIDER_FAILURE_TEXT));
        std::env::remove_var("OPENAI_API_KEY_MISSING_FOR_TEST");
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

    #[tokio::test]
    async fn gov_user_echo_returns_text_payload_without_envelope() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }
        {
            let mut behavior = node.behavior.write().await;
            *behavior = Some(NodeBehavior::Echo);
        }

        let msg = sample_user_request_with_context(
            json!({ "thread_id": "frontdesk-thread-2" }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        let response = node
            .on_message(msg)
            .await
            .expect("on_message should not fail")
            .expect("response should exist");
        assert_eq!(
            response.payload.get("type").and_then(Value::as_str),
            Some("text")
        );
        assert_eq!(
            extract_text(&response.payload).as_deref(),
            Some("Echo: hello")
        );
    }

    #[tokio::test]
    async fn gov_user_echo_with_response_envelope_returns_structured_text_payload() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }
        {
            let mut behavior = node.behavior.write().await;
            *behavior = Some(NodeBehavior::Echo);
        }

        let msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-structured-2",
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
        let response = node
            .on_message(msg)
            .await
            .expect("on_message should not fail")
            .expect("response should exist");
        assert_eq!(
            response.payload.get("type").and_then(Value::as_str),
            Some("text")
        );
        let content = extract_text(&response.payload).expect("structured text");
        let structured: Value = serde_json::from_str(&content).expect("valid structured json");
        // A plain conversational turn (Echo: no tool call, no thread_state written) must NOT be
        // reported as a completed registration — that was the false-REGISTERED bug. The response is
        // structured (envelope present) but success=false with error_code=in_conversation.
        assert_eq!(
            structured.get("success").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            structured.get("human_message").and_then(Value::as_str),
            Some("Echo: hello")
        );
        assert_eq!(
            structured.get("error_code").and_then(Value::as_str),
            Some("in_conversation")
        );
    }

    #[tokio::test]
    async fn frontdesk_rejects_invalid_response_envelope() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }
        {
            let mut behavior = node.behavior.write().await;
            *behavior = Some(NodeBehavior::Echo);
        }

        let msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-invalid-envelope",
                "response_envelope": {
                    "kind": "json_object_v1",
                    "required": ["success"]
                }
            }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        let err = node
            .on_message(msg)
            .await
            .expect_err("invalid envelope should fail");
        assert!(matches!(
            err,
            fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract { .. }
        ));
    }

    #[tokio::test]
    async fn frontdesk_rejects_unfulfillable_response_envelope() {
        let node = test_node();
        {
            let mut state = node.control_plane.write().await;
            state.current_state = NodeLifecycleState::Configured;
        }
        {
            let mut behavior = node.behavior.write().await;
            *behavior = Some(NodeBehavior::Echo);
        }

        let msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-unfulfillable-envelope",
                "response_envelope": {
                    "kind": "json_object_v1",
                    "required": ["success", "human_message", "missing_fields"],
                    "properties": {
                        "success": { "type": "boolean" },
                        "human_message": { "type": "string" },
                        "missing_fields": { "type": "string" }
                    }
                }
            }),
            Some("ilk:11111111-1111-4111-8111-111111111111"),
        );
        let err = node
            .on_message(msg)
            .await
            .expect_err("unfulfillable envelope should fail");
        assert!(matches!(
            err,
            fluxbee_ai_sdk::errors::AiSdkError::InvalidResponseContract { .. }
        ));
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
    fn frontdesk_registry_exposes_ilk_register_by_default() {
        let node = test_node();
        let registry = node
            .build_tool_registry(&BehaviorContext::default())
            .expect("registry");
        let names = registry
            .definitions()
            .into_iter()
            .map(|d| d.name)
            .collect::<Vec<_>>();
        assert!(names.iter().any(|name| name == "ilk_register"));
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
        assert_eq!(src_ilk_source(&msg), "meta");
    }

    #[test]
    fn extract_src_ilk_does_not_read_legacy_meta_context() {
        let msg = sample_user_request_with_context(
            json!({ "src_ilk": "ilk:11111111-1111-4111-8111-111111111111" }),
            None,
        );
        assert_eq!(extract_src_ilk(&msg), None);
        assert_eq!(src_ilk_source(&msg), "missing");
    }

    #[test]
    fn extract_src_ilk_reports_missing_when_absent() {
        let msg = sample_user_request_with_context(json!({}), None);
        assert_eq!(extract_src_ilk(&msg), None);
        assert_eq!(src_ilk_source(&msg), "missing");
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

    /// As in ai.generic: a model call that times out is retryable only while no tool has run
    /// (here `ilk_register` could already have registered the person).
    #[test]
    fn a_failure_after_a_tool_ran_is_not_retryable() {
        let timeout = fluxbee_ai_sdk::errors::AiSdkError::Timeout("model call".to_string());
        assert_eq!(
            ai_chat_failure_payload(&timeout, false)["retryable"],
            json!(true)
        );
        let after = ai_chat_failure_payload(&timeout, true);
        assert_eq!(after["code"], json!("provider_timeout"));
        assert_eq!(after["retryable"], json!(false));
    }

    #[test]
    fn a_cut_answer_has_the_same_error_code_as_in_ai_generic() {
        for (provider, limit) in [
            (AiProvider::OpenAi, "max_output_tokens"),
            (AiProvider::Anthropic, "max_tokens"),
        ] {
            let payload =
                ai_runtime_error_payload(&fluxbee_ai_sdk::errors::AiSdkError::Truncated {
                    provider,
                    limit,
                });
            assert_eq!(
                payload["code"],
                json!("provider_output_truncated"),
                "{provider}"
            );
            assert_eq!(payload["retryable"], json!(false));
        }
    }

    fn provider_error(status: u16, param: Option<&str>) -> ProviderError {
        ProviderError {
            provider: AiProvider::Anthropic,
            status,
            error_type: "invalid_request_error".to_string(),
            param: param.map(str::to_string),
            request_id: None,
            message: "Invalid value".to_string(),
        }
    }

    /// As in ai.generic: a provider's error status gets the payload of its kind, from the SDK's
    /// typed error (FINDINGS A-184).
    #[test]
    fn a_provider_error_status_gets_the_same_payload_as_in_ai_generic() {
        for (status, code, retryable) in [
            (400, "provider_invalid_request", false),
            (401, "provider_auth_error", false),
            (408, "provider_timeout", true),
            (409, "provider_error", true),
            (429, "provider_rate_limited", true),
            (529, "provider_unavailable", true),
        ] {
            let payload = provider_error_payload(&provider_error(status, None));
            assert_eq!(payload["code"], json!(code), "{status}");
            assert_eq!(payload["retryable"], json!(retryable), "{status}");
            assert_eq!(payload["provider_status"], json!(status));
        }
        assert_eq!(
            provider_error_payload(&provider_error(400, Some("input[0].content[1].file_url")))
                ["code"],
            json!("provider_attachment_invalid_request")
        );
    }

    /// As in ai.generic: when the provider gives no answer, a person gets the fixed text as the
    /// frontdesk's text, and a response envelope's sender (io.api, SY.cloud) the error payload it
    /// reads, whose `reply` is the fixed text (FINDINGS A-184).
    #[test]
    fn a_provider_failure_reaches_the_person_as_the_fixed_text() {
        for err in [
            fluxbee_ai_sdk::errors::AiSdkError::Provider(provider_error(503, None)),
            fluxbee_ai_sdk::errors::AiSdkError::Refused {
                provider: AiProvider::OpenAi,
                reason: "refusal",
            },
            fluxbee_ai_sdk::errors::AiSdkError::Timeout("model call".to_string()),
            fluxbee_ai_sdk::errors::AiSdkError::NoAnswer {
                provider: AiProvider::Anthropic,
                reason: "stop_reason=end_turn".to_string(),
            },
            fluxbee_ai_sdk::errors::AiSdkError::MissingKey {
                provider: AiProvider::Anthropic,
                reason: "SY.vault has no anthropic key for the frontdesk".to_string(),
            },
        ] {
            let (payload, reply) = ai_chat_failure_reply(&err, false, false);
            assert_eq!(reply, "provider_failure_text", "{err}");
            assert_eq!(payload["type"], json!("text"), "{err}");
            assert_eq!(payload["content"], json!(PROVIDER_FAILURE_TEXT), "{err}");
            let (payload, reply) = ai_chat_failure_reply(&err, true, false);
            assert_eq!(reply, "error_payload", "{err}");
            assert_eq!(payload["type"], json!("error"), "{err}");
            assert_eq!(payload["reply"], json!(PROVIDER_FAILURE_TEXT), "{err}");
        }
        // A cut answer keeps its error payload, with no reply.
        let (payload, reply) = ai_chat_failure_reply(
            &fluxbee_ai_sdk::errors::AiSdkError::Truncated {
                provider: AiProvider::OpenAi,
                limit: "max_output_tokens",
            },
            false,
            false,
        );
        assert_eq!(reply, "error_payload");
        assert_eq!(payload["code"], json!("provider_output_truncated"));
        assert_eq!(payload.get("reply"), None);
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

    #[tokio::test]
    async fn a_conversation_of_a_root_tenant_case_ends_before_the_llm() {
        // No LLM configured: a case of the root tenant still gets its final answer.
        let (node, state) = test_node_with_state();
        let mut msg = sample_user_request_with_context(
            json!({
                "thread_id": "frontdesk-thread-root",
                "response_envelope": producer_contract()
            }),
            Some(ROOT_ILK),
        );
        msg.payload = json!({ "type": "text", "content": "hello, I want to register" });
        let reply = structured_reply(&node, msg).await;
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "tenant_not_registrable");
        assert!(state.0.lock().expect("thread state").is_empty());

        // Without an envelope the person reads the human message.
        let plain = sample_user_request_with_context(
            json!({ "thread_id": "frontdesk-thread-root" }),
            Some(ROOT_ILK),
        );
        let response = node
            .on_message(plain)
            .await
            .expect("on_message")
            .expect("response");
        let text = extract_text(&response.payload).expect("text");
        assert!(
            text.contains("it does not belong to any organization"),
            "{text}"
        );

        // Any other case goes on to the conversation, which here needs the LLM.
        let other = sample_user_request_with_context(
            json!({ "thread_id": "frontdesk-thread-other" }),
            Some(TEST_ILK),
        );
        let response = node
            .on_message(other)
            .await
            .expect("on_message")
            .expect("response");
        assert_eq!(response.payload["code"], "node_not_configured");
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
        node.control_plane.write().await.current_state = NodeLifecycleState::Configured;
        *node.behavior.write().await = Some(NodeBehavior::Echo);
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
        node.on_message(msg)
            .await
            .expect("on_message should not fail")
            .expect("response should exist");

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
            email: "ana@example.com".to_string(),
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
        node.control_plane.write().await.current_state = NodeLifecycleState::Configured;
        *node.behavior.write().await = Some(NodeBehavior::Echo);
        let mut msg = structured_handoff(TEST_ILK, None);
        msg.meta.msg = None;
        let (logs, _guard) = LogCapture::start();
        node.on_message(msg)
            .await
            .expect("on_message")
            .expect("response");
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

        // The LLM's state tools write the case's own state, whatever key they are given.
        let ctx = BehaviorContext {
            src_ilk: Some(TEST_ILK.to_string()),
            ..BehaviorContext::default()
        };
        let registry = node.build_tool_registry(&ctx).expect("registry");
        let put = registry.get("thread_state_put").expect("thread_state_put");
        put.call(json!({
            "state_key": key,
            "data": {"status": "collecting",
                     "collected": {"name": "Ana", "email": "other@example.com"}}
        }))
        .await
        .expect("put");
        {
            let records = state.0.lock().expect("thread state");
            assert_eq!(records[&key]["email"], "ana@example.com");
            assert_eq!(records[TEST_ILK]["collected"]["email"], "other@example.com");
        }

        // The conversation registers the vouched email, and the typed one only as a claim.
        let register = registry.get("ilk_register").expect("ilk_register");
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
        // A message without src_ilk (the router sends senders with no ILK here): no state tools,
        // and ilk_register registers nobody, whatever ILK the model names.
        let (node, state) = test_node_with_state();
        state.0.lock().expect("thread state").insert(
            vouched_email_key(TEST_ILK),
            json!({ "email": "ana@example.com" }),
        );
        let registry = node
            .build_tool_registry(&BehaviorContext::default())
            .expect("registry");
        for name in [
            "thread_state_get",
            "thread_state_put",
            "thread_state_delete",
        ] {
            assert!(registry.get(name).is_none(), "{name}");
        }
        let register = registry.get("ilk_register").expect("ilk_register");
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

    /// SY.identity as a test scripts it: one answer per `ILK_REGISTER`, the last one repeated.
    /// It keeps the timeout each call was given.
    struct ScriptedIdentity {
        answers: Vec<IdentityAnswer>,
        calls: std::sync::atomic::AtomicUsize,
        timeouts: Mutex<Vec<Duration>>,
    }

    impl ScriptedIdentity {
        fn new(answers: &[IdentityAnswer]) -> Arc<Self> {
            Arc::new(Self {
                answers: answers.to_vec(),
                calls: std::sync::atomic::AtomicUsize::new(0),
                timeouts: Mutex::new(Vec::new()),
            })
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

    /// What the no-loop rule had the model save after `ilk_register` failed with `error_code`.
    fn closed_case(error_code: &str) -> Value {
        json!({
            "status": "completed_error",
            "collected": { "name": "Ana", "email": "ana@example.com" },
            "tenant_id": TEST_TENANT,
            "register_attempted": true,
            "register_error": { "error_code": error_code, "message": "failed to register ilk" }
        })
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

    /// The same deadline on both paths: a handoff and a conversation's `ilk_register` answer
    /// within it when SY.identity does not answer, and the case stays open.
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

    /// A conversational turn of the test case.
    fn turn_ctx() -> BehaviorContext {
        BehaviorContext {
            src_ilk: Some(TEST_ILK.to_string()),
            ..BehaviorContext::default()
        }
    }

    /// A case whose data the person is asked to confirm, as the model saves it before asking.
    fn awaiting_case() -> Value {
        json!({
            "status": "awaiting_confirmation",
            "collected": { "name": "Ana", "email": "ana@example.com" },
            "tenant_id": TEST_TENANT,
            "register_attempted": false,
            "register_error": null
        })
    }

    fn save_case(state: &MemoryThreadState, case: Value) {
        state
            .0
            .lock()
            .expect("thread state")
            .insert(TEST_ILK.to_string(), case);
    }

    /// The model's `ilk_register` in a turn: through the turn's registry, as the runner calls it.
    async fn register_in_turn(node: &GenericAiNode, ctx: &BehaviorContext) -> Value {
        node.build_tool_registry(ctx)
            .expect("registry")
            .get("ilk_register")
            .expect("ilk_register")
            .call(register_ana())
            .await
            .expect("tool call")
    }

    /// The turn's result is its own attempt's: the turn whose `ilk_register` failed for a reason
    /// that may pass answers IDENTITY_UNAVAILABLE, and the case awaits the confirmation with that
    /// failure saved for the model, though the model saved nothing. A later turn, while the case
    /// only awaits the confirmation, answers what a case awaiting it answers before any attempt:
    /// no error.
    #[tokio::test]
    async fn only_the_turn_of_a_transient_failure_answers_it() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Rejected("DB_NOT_READY")]);
        let (node, state) = test_node_with_identity(&identity);
        let model_text = || "Shall I register Ana, ana@example.com?".to_string();

        // Before any attempt.
        save_case(&state, awaiting_case());
        let before = node
            .build_frontdesk_result_for_conversation(&turn_ctx(), model_text(), None)
            .await
            .expect("result");
        assert_eq!(before.status, "needs_input");
        assert_eq!(before.result_code, "MISSING_REQUIRED_FIELDS");

        // The person confirms; SY.identity cannot write yet.
        let ctx = turn_ctx();
        let out = register_in_turn(&node, &ctx).await;
        assert_eq!(out["retryable"], true);
        let result = node
            .build_frontdesk_result_for_conversation(&ctx, model_text(), None)
            .await
            .expect("result");
        assert_eq!(result.status, "error");
        assert_eq!(result.result_code, "IDENTITY_UNAVAILABLE");
        assert_eq!(result.error_code.as_deref(), Some("DB_NOT_READY"));
        assert_eq!(result.tenant_id.as_deref(), Some(TEST_TENANT));
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["register_attempted"], false);
        assert_eq!(kept["register_error"]["error_code"], "DB_NOT_READY");

        // A later turn without an attempt: the same answer as before any, and the failure stays
        // saved for the model.
        let later = node
            .build_frontdesk_result_for_conversation(&turn_ctx(), model_text(), None)
            .await
            .expect("result");
        assert_eq!(later.status, before.status);
        assert_eq!(later.result_code, before.result_code);
        assert_eq!(later.missing_fields, before.missing_fields);
        assert_eq!(later.error_code, None);
        assert_eq!(
            kept_case(&state)["register_error"]["error_code"],
            "DB_NOT_READY"
        );
    }

    /// FINDINGS A-303: in a conversation, a case whose tenant cannot be read, after reading the
    /// identity SHM again, is the turn's attempt that may pass: the tool sends nothing and answers
    /// retryable, a later call in the turn gets that answer and reads nothing again, the turn
    /// answers IDENTITY_UNAVAILABLE, and the case awaits the confirmation that retries it, which
    /// registers once the region reads.
    #[tokio::test]
    async fn a_turn_whose_case_tenant_cannot_be_read_awaits_the_confirmation() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (mut node, state) = test_node_with_identity(&identity);
        let (unreadable, reads) = flaky_ilk_tenant(usize::MAX);
        node.ilk_tenant = unreadable;
        save_case(&state, awaiting_case());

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

        let result = node
            .build_frontdesk_result_for_conversation(
                &ctx,
                "The registration could not be done right now.".to_string(),
                None,
            )
            .await
            .expect("result");
        assert_eq!(result.status, "error");
        assert_eq!(result.result_code, "IDENTITY_UNAVAILABLE");
        assert_eq!(result.error_code.as_deref(), Some(CASE_TENANT_UNREADABLE));
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["register_error"]["error_code"], CASE_TENANT_UNREADABLE);

        // A case closed on it, by a model that did not follow the prompt, is open again.
        let mut closed: FrontdeskThreadState =
            serde_json::from_value(closed_case(CASE_TENANT_UNREADABLE)).expect("case");
        assert!(closed.reopen_failed_for_now());

        // The person confirms again, the region reads: the next turn registers.
        node.ilk_tenant = test_ilk_tenant();
        let out = register_in_turn(&node, &turn_ctx()).await;
        assert_eq!(out["status"], "ok", "{out}");
        assert_eq!(identity.calls(), 1);
    }

    /// At most one ILK_REGISTER per turn, whatever the model does: a later `ilk_register` in the
    /// turn gets the answer of the turn's registration and sends nothing, so it can neither
    /// register again without the vouched email the first one used nor turn a registration into a
    /// failure. A call that sent nothing does not count.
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
        save_case(&state, awaiting_case());
        let ctx = turn_ctx();
        let registry = node.build_tool_registry(&ctx).expect("registry");
        let register = registry.get("ilk_register").expect("ilk_register");

        let unnamed = register
            .call(json!({ "identity_candidate": { "name": " ", "email": "ana@example.com" } }))
            .await
            .expect("tool call");
        assert_eq!(unnamed["error_code"], "invalid_identity_candidate");
        assert_eq!(identity.calls(), 0);

        let first = register.call(register_ana()).await.expect("tool call");
        assert_eq!(first["status"], "ok");
        let again = register.call(register_ana()).await.expect("tool call");
        assert_eq!(again, first);
        assert_eq!(identity.calls(), 1);

        // The model saves the case as registered: the turn answers so.
        save_case(
            &state,
            json!({
                "status": "completed",
                "collected": { "name": "Ana", "email": "ana@example.com" },
                "tenant_id": TEST_TENANT,
                "registration_status": "complete"
            }),
        );
        let result = node
            .build_frontdesk_result_for_conversation(&ctx, "Done.".to_string(), None)
            .await
            .expect("result");
        assert_eq!(result.status, "ok");
        assert_eq!(kept_case(&state)["status"], "completed");
    }

    /// A model that closes the case on a failure that may pass does not end it: the turn of that
    /// attempt answers IDENTITY_UNAVAILABLE and the case awaits the confirmation that retries it.
    /// One closed that way earlier, by an older prompt, is open again and no error. A final
    /// failure ends the case.
    #[tokio::test]
    async fn the_conversation_keeps_open_a_case_closed_on_a_transient_failure() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Unreachable]);
        let (node, state) = test_node_with_identity(&identity);
        let model_text = || "The registration could not be done right now.".to_string();

        save_case(&state, awaiting_case());
        let ctx = turn_ctx();
        register_in_turn(&node, &ctx).await;
        save_case(&state, closed_case("UNREACHABLE"));
        let result = node
            .build_frontdesk_result_for_conversation(&ctx, model_text(), None)
            .await
            .expect("result");
        assert_eq!(result.status, "error");
        assert_eq!(result.result_code, "IDENTITY_UNAVAILABLE");
        assert_eq!(result.error_code.as_deref(), Some("UNREACHABLE"));
        assert_eq!(result.human_message, model_text());
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["register_attempted"], false);
        assert_eq!(kept["collected"]["email"], "ana@example.com");

        save_case(&state, closed_case("UNREACHABLE"));
        let result = node
            .build_frontdesk_result_for_conversation(&turn_ctx(), model_text(), None)
            .await
            .expect("result");
        assert_eq!(result.status, "needs_input");
        assert_eq!(result.result_code, "MISSING_REQUIRED_FIELDS");
        assert_eq!(kept_case(&state)["status"], "awaiting_confirmation");

        save_case(&state, closed_case("TENANT_PENDING"));
        let result = node
            .build_frontdesk_result_for_conversation(&turn_ctx(), model_text(), None)
            .await
            .expect("result");
        assert_eq!(result.result_code, "REGISTER_FAILED");
        assert_eq!(kept_case(&state)["status"], "completed_error");
    }

    /// A case the no-loop rule closed on a failure that may pass is open again when the person
    /// writes, before the model reads it: that turn made no attempt, so it answers as a case
    /// awaiting confirmation, and the confirmation retries the registration. One closed for good
    /// stays closed.
    #[tokio::test]
    async fn a_case_closed_on_a_transient_failure_is_reopened_by_a_confirmation() {
        let identity = ScriptedIdentity::new(&[IdentityAnswer::Registered]);
        let (node, state) = test_node_with_identity(&identity);
        node.control_plane.write().await.current_state = NodeLifecycleState::Configured;
        // No model here: the turn runs, and what it leaves for the model is checked.
        *node.behavior.write().await = Some(NodeBehavior::Echo);
        let hello = || {
            sample_user_request_with_context(
                json!({
                    "thread_id": "frontdesk-thread-reopen",
                    "response_envelope": producer_contract()
                }),
                Some(TEST_ILK),
            )
        };

        save_case(&state, closed_case("UNREACHABLE"));
        let reads_before = state.case_reads().len();
        let reply = structured_reply(&node, hello()).await;
        // The turn's start reads the case as saved and reopens it there: from then on the store
        // holds it open, which is what the model reads (thread_state_get), and what the result's
        // read, the next one, finds before the result is built.
        let reads = state.case_reads()[reads_before..].to_vec();
        assert_eq!(reads.len(), 2, "{reads:?}");
        assert_eq!(reads[0]["status"], "completed_error");
        assert_eq!(reads[1]["status"], "awaiting_confirmation");
        assert_eq!(reads[1]["register_attempted"], false);
        assert_eq!(reply["success"], false);
        assert_eq!(reply["error_code"], "missing_required_fields");
        let kept = kept_case(&state);
        assert_eq!(kept["status"], "awaiting_confirmation");
        assert_eq!(kept["register_attempted"], false);
        assert_eq!(kept["register_error"]["error_code"], "UNREACHABLE");

        // The model calls ilk_register on the person's confirmation: the person is registered.
        let out = register_in_turn(&node, &turn_ctx()).await;
        assert_eq!(out["status"], "ok");
        assert_eq!(identity.calls(), 1);

        save_case(&state, closed_case("TENANT_PENDING"));
        let reply = structured_reply(&node, hello()).await;
        assert_eq!(reply["error_code"], "register_failed");
        assert_eq!(kept_case(&state)["status"], "completed_error");
    }

    /// The prompt's no-loop rule: one `ilk_register` per turn, a transient failure keeps the case
    /// awaiting confirmation, and a later confirmation retries it; a failure saved on a case
    /// awaiting confirmation is no error to the person.
    #[test]
    fn the_prompt_keeps_a_case_open_after_a_transient_failure() {
        let prompt = frontdesk_default_instructions();
        assert!(prompt.contains("at most one ilk_register call per turn"));
        let transient = prompt.find("retryable=true").expect("the transient branch");
        let keep_open = prompt
            .find("keep status=awaiting_confirmation")
            .expect("the case stays open");
        let closed = prompt.find("retryable=false").expect("the final branch");
        assert!(transient < keep_open && keep_open < closed);
        assert!(prompt.contains("A later turn's positive confirmation"));
        assert!(prompt.contains("the case is open, and that is not an error"));
        assert!(prompt.contains("do not present it as an error"));
        assert!(!prompt.contains("If register_attempted==true"));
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
        let mut texts = vec![PROVIDER_FAILURE_TEXT.to_string()];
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
        // What a sender gets while the conversation cannot run.
        for payload in [
            node_not_configured_payload(NodeLifecycleState::Unconfigured),
            node_runtime_not_ready_payload(),
            invalid_payload_missing_thread_id(),
        ] {
            texts.push(payload["message"].as_str().expect("text").to_string());
        }
        assert_eq!(texts.len(), 17);
        for text in &texts {
            assert_english(text);
        }
    }

    /// The model answers in the person's language: the prompt names none, and it still reads a
    /// confirmation in the forms it lists.
    #[test]
    fn the_prompt_names_no_language() {
        let prompt = frontdesk_default_instructions().to_lowercase();
        for language in [
            "spanish", "english", "español", "espanol", "inglés", "ingles",
        ] {
            assert!(!prompt.contains(language), "{language}");
        }
        assert!(prompt.contains("answer in the language the person writes in"));
        assert!(prompt.contains("keep replies short"));
        for word in [
            "yes",
            "confirm",
            "sí",
            "confirmo",
            "de acuerdo",
            "incorrecto",
        ] {
            assert!(prompt.contains(word), "{word}");
        }
    }
}
