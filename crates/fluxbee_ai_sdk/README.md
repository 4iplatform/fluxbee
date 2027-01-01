# fluxbee-ai-sdk

The AI layer on top of [`fluxbee-sdk`](../fluxbee_sdk/README.md). Every model call in Fluxbee goes
through it: `ai.generic` (every `AI.*` node), SY.frontdesk.gov, SY.architect, SY.admin's executor and
SY.cognition.

It provides:

- the only way to call a model: two factories that return an OpenAI or Anthropic client, and every
  call they make is charged to a tenant (usage records);
- the tool loop: `FunctionCallingRunner`, `FunctionTool`, `FunctionToolRegistry`, and the card an
  agent's tool is declared by (`AgentTool`, `ToolCard`, `ToolCatalog`);
- immediate conversation memory and a helper that refreshes its summary;
- thread-state tools and their LanceDB store;
- a Digital Executive's own files (`MEMORY.md`, `EVENTS.md`) and its two tools over them, its
  zone (`EdZone`), and its tasks with their four tools;
- the AI node runtime (`AiNode`, `NodeRuntime`), reply builders, and helpers for `text/v1` input
  (attachments) and output (artifacts).

## Calling a model

### The provider and the key

- **The hive's provider** is the `ai:` section of `/etc/fluxbee/hive.yaml`, read as a
  `HiveAiConfig`. `HiveAiConfig::effective()` returns the provider and the model configured for it.
  Without the section, `HiveAiConfig::fallback()` applies: OpenAI with `gpt-5.5`
  (`DEFAULT_HIVE_OPENAI_MODEL`). The SY nodes that call a model (SY.cognition, Archi, SY.admin's
  executor, the frontdesk) use it. An `ai.generic` node takes the hive's provider and the hive's
  model for that provider (`ai.providers.<provider>.model`; the fallback's `gpt-5.5` for OpenAI
  without the section) unless it names its own in `behavior.provider` and `behavior.model`
  (docs/agent-tools-v1.md T8, FINDINGS A-104).

  ```yaml
  ai:
    default_provider: openai        # openai | anthropic
    providers:
      openai:
        model: "gpt-5.5"
  ```

- **The installation file** ([hive-config-update-v1](../../docs/hive-config-update-v1.md) §4) will
  hold the operator's `ai` for the whole installation, one version on every hive:
  `installation/installation.json` in the hive's dist (`installation_file_path(dist_root)`;
  `INSTALLATION_FILE_PATH` under the default dist), written by the motherbee's orchestrator and
  received through dist.
  - `ai_settings_at(path, || hive_yaml_ai)` returns its `ai`, with its version and sha256, once
    the hive holds it. Until then it returns the `ai` of the hive's own hive.yaml, which the
    closure reads only in that case (`AiSettingsSource::HiveYaml`; a reader says so).
  - A file that is there and is not a valid one is an error, never a fallback to an older
    hive.yaml: whether a reader stops on it or reports it and goes on is the reader's call.
  - Valid (`InstallationFile::validate`, which `parse` and `render` both apply): this release's
    schema, a version of 1 or more, and an `ai` whose default provider has its model and whose
    every provider named has one.
  - `installation_file_state(path)` tells `/versions` what a hive holds: absent, valid, or invalid
    with the sha256 of its bytes and why.

  ```json
  {
    "schema_version": 1,
    "version": 1,
    "ai": {
      "default_provider": "anthropic",
      "providers": {
        "openai": { "model": "gpt-5.5" },
        "anthropic": { "model": "claude-sonnet-5-5" }
      }
    }
  }
  ```

- **The key comes from SY.vault, never from config.** Look it up with
  `fluxbee_sdk::VaultClient::resolve_resource(provider.resource_type(), tenant, timeout)`.
  `AiProvider::resource_type()` gives `openai` or `anthropic`. The lookup returns the key the node
  owns, else one assigned to it, else its tenant's general key.

### The two factories

```rust
pub fn create_llm_client(
    provider: AiProvider,
    api_key: impl Into<String>,
    base_url: Option<String>,
    account: AiAccount,
) -> Arc<dyn LlmClient>;

pub fn create_function_calling_model(
    provider: AiProvider,
    api_key: impl Into<String>,
    base_url: Option<String>,
    model: impl Into<String>,
    system: Option<String>,
    model_settings: ModelSettings,
    account: AiAccount,
) -> Arc<dyn FunctionCallingModel>;
```

- **The factories are the only way in.** Since 0.1.79 the provider clients are private to the SDK.
- **`create_llm_client`** is the plain path: `LlmClient::generate(LlmRequest)`.
- **`create_function_calling_model`** is the tool-loop path, run by `FunctionCallingRunner`.
- **`account`** says who spends and who pays (see [Usage records](#usage-records-who-pays-for-each-call)).
- **`base_url`:** pass `None` for the provider's own endpoint. When set, it is the full URL the
  request is posted to: `https://api.openai.com/v1/responses` or `https://api.anthropic.com/v1/messages`.
- **`ModelSettings { temperature, top_p, max_output_tokens }`:**
  - leave `temperature` unset: current models reject it (gpt-5.5 and Claude 5, FINDINGS A-69);
  - Anthropic needs a token limit on every request, so the SDK sends 8,192 when
    `max_output_tokens` is unset (4,096 until 0.1.241, FINDINGS A-574); OpenAI uses the
    model's default;
  - an answer cut at the limit is an error on both providers, plain path and tool turns alike
    (`AiSdkError::Truncated`, `is_truncated_answer`); its usage record says `truncated`.
- **Each call is retried the same way on both providers** (`send` in `llm.rs`, FINDINGS A-184):
  - up to 3 attempts, on a transport error and on 408, 409, 429 or any 5xx, or as the provider's
    `x-should-retry` says;
  - the wait is the provider's `retry-after-ms` or `retry-after` (at most 60 s), else 0.5 s
    doubling, with jitter. Each retry is logged before its wait, with the status and the request
    id, so a caller whose own deadline is shorter (cognition's 8 s) still leaves the line;
  - the status and the headers decide before the body is read, so a proxy's 502 with an HTML
    page keeps its status.
- **The errors are typed** (`errors.rs`), and a caller matches the type, never the text:
  - **`AiSdkError::Provider(ProviderError)`:** the provider answered an error status after the
    retries: its `provider`, `status`, `kind()` (`InvalidRequest`, `Auth`, `Timeout`,
    `RateLimited`, `Unavailable`, `Other`), the body's `error_type`, OpenAI's `param` (the request
    field it refused), the `request_id` and the `message`. Never the body itself: OpenAI's 401
    echoes the key, and the message is scrubbed of it. Its `Display` is one line for the log,
    `anthropic error status=429 type=rate_limit_error request_id=… message=…`.
  - **`AiSdkError::Refused`:** the model declined: Anthropic's `stop_reason: refusal`, an OpenAI
    refusal part with no text, or OpenAI's content filter (`status: incomplete`, reason
    `content_filter`), whatever text came before the cut. A tool turn that refuses is this error
    too, never an empty turn its caller asks again, nor a call to run.
  - **`AiSdkError::NoAnswer`:** a 2xx with nothing to send, no text or only blanks, and no
    refusal; its `reason` says what the answer held (`stop_reason=…`, `status=…`). A tool turn's
    blank text is `None`.
  - **`AiSdkError::MissingKey`:** there is no key to ask the provider with; the caller makes it
    when SY.vault gives none.
  - **`is_provider_failure()`:** the provider gave no answer: `MissingKey`, `Provider`, `Http` (no
    connection, or an answer that could not be read), `Timeout`, `NoAnswer` or `Refused`. Neither
    the request nor its contract is at fault, and a cut answer (`Truncated`) is not one. An AI node
    answers a person with `PROVIDER_FAILURE_TEXT` then, one fixed text in English, and logs the
    error (the operator's call of 2026-11-08): as its text with no contract, and in the error
    payload's `reply` under a WF's menu or a response envelope. SY.cognition counts it apart from
    an invalid output.
- **Every call has `MODEL_CALL_TIMEOUT` (5 min),** the provider's own retries included (each
  provider's `send`). Past it the call fails with `AiSdkError::Timeout` and its usage record says
  `abandoned`. The bound is for stuck connections: a long reasoning answer or an Archi stage fits
  in it.
- **Prompt caching on Anthropic:** a tool turn marks two cache breakpoints,
  `cache_control: {"type": "ephemeral"}`, on the last tool definition and on the `system` prompt
  given to the factory. The tools and that prompt are the same on every turn, so Anthropic reads
  them from its prompt cache (5 min) instead of billing them in full; the usage record counts them
  as `cache_read` and `cache_write`. The run's own system text (immediate memory) goes after the
  breakpoints, in a block of its own. A prompt shorter than the model's minimum is sent uncached,
  without an error. OpenAI caches a repeated prefix by itself. The plain path marks nothing.
  A change of `tool_choice` (below) keeps the cached tools and system prompt; only the messages'
  cache goes.

### A tool loop

```rust
use fluxbee_ai_sdk::{
    create_function_calling_model, AiAccount, AiProvider, FunctionCallingConfig,
    FunctionCallingRunner, FunctionToolRegistry, ModelSettings, TenantSource, UsageRecorder,
};

// Once per process, after the node joined its router (`dispatcher: Arc<RouterDispatcher>`).
let usage = UsageRecorder::start(dispatcher.clone());

// Per operation: this node spends and its own tenant pays.
let account = AiAccount::charge(
    usage.clone(),
    "AI.sales@motherbee",
    fluxbee_sdk::read_self_tenant_from_env(),
    TenantSource::Node,
)
.with_node_ilk(fluxbee_sdk::read_self_ilk_from_env())
.with_counterpart(msg.meta.src_ilk.clone())
.with_trace(Some(msg.routing.trace_id.clone()))
.with_thread(msg.meta.thread_id.clone());

let model = create_function_calling_model(
    AiProvider::OpenAi,
    api_key, // from SY.vault
    None,    // the provider's endpoint
    "gpt-5.5",
    Some("You are a Fluxbee node.".to_string()),
    ModelSettings::default(),
    account,
);
let tools = FunctionToolRegistry::new();
let runner = FunctionCallingRunner::new(FunctionCallingConfig::default()); // max_turns: 8
let result = runner.run(model.as_ref(), &tools, "hello").await?;
let answer = result.final_assistant_text;
```

- A run that needs more than `max_turns` model turns ends in an error.
- **To go on with a run:** `run_items(model, tools, items)` runs the loop from a run's own items, as
  `result.items` gives them, with what the caller adds. No tool it ran is run again, and `max_turns`
  counts from there. ai.generic asks so a model that ended its turn with no text (FINDINGS A-457).
- **After a failed run, whether a tool ran:** run the loop through
  `ToolRunWatch::new(model.as_ref(), &tool_ran)` (an `AtomicBool`). Once a tool has run, a failure
  is not retryable: sending the same request again would run that tool again.
- `result.tokens_used` sums what the provider reported over the run: each turn's whole prompt,
  cached or not, and its answer.
- The runner cuts a text input at 1,200 characters. A longer input has to go as
  `FunctionRunInput::current_user_parts`, which is sent as it is.
- **An answer schema** (FINDINGS A-150):
  `FunctionCallingConfig { output_schema: Some(spec), ..FunctionCallingConfig::default() }` asks
  the provider for `spec` on every turn, next to the tools, since any turn without a tool call is
  the final answer.
  - Anthropic gets the plain path's `output_config.format`: structured outputs hold the model's
    text to the schema and leave its tool calls and its thinking free. A model that refuses
    `output_config` with a 400 has that turn asked again without it.
  - OpenAI gets `text.format`, and holds the text to it only when `spec` is `strict`, which OpenAI
    accepts only with every property required. A 400 that names `text.format` (a strict schema
    with an optional property, or a model without `json_schema`) has that turn asked again without
    it.
  - The runner does not check the answer, and adds no instruction: the caller does, as ai.generic
    does with a response contract (`build_output_schema_fallback_instruction` in its system prompt;
    the object checked afterwards only when the contract names a `text_field`).
  - The schema is the same on every turn of a run, so the turns still read Anthropic's prompt
    cache; a different `output_config` invalidates it.
- **Whether the model may call the tools** (since 0.1.142, FINDINGS A-327):
  `FunctionCallingConfig { tool_choice: ToolChoice::None, ..FunctionCallingConfig::default() }`
  offers the model the tools and lets it call none of them; `ToolChoice::Auto`, the default, lets
  it decide.
  - Anthropic gets `tool_choice: {"type": "none"}` and OpenAI `tool_choice: "none"`. `Auto` sends
    no `tool_choice`, as before, and nor does a turn without tools.
  - What it is for: a turn that must not act, but whose prompt should start as the turns before it
    did, so it reads their prompt cache. Anthropic caches tools, then system, then messages, and
    keeps the cached tools and system prompt across a change of `tool_choice`: the same tools and
    system prompt under `None` read what a turn under `Auto` cached, where a turn without the
    tools writes its prompt to the cache again. No node sends `None` yet: Archi's explanation turn
    after a `CONFIRM` is to, in SY.architect's first release after this one (FINDINGS A-327).
  - The runner runs no tool under `None`: a turn that returns a call anyway (the provider did not
    hold the model to it) ends the run with an error, and the call is never made.
  - The choices that force a call (Anthropic's `any` and `tool`, OpenAI's `required`) are not
    there: Claude Opus 5.5 and Claude Sonnet 5.5 refuse them with a 400.

### A plain call

```rust
use fluxbee_ai_sdk::{create_llm_client, AiProvider, LlmClient, LlmRequest};

let llm = create_llm_client(AiProvider::OpenAi, api_key, None, account);
let response = llm
    .generate(LlmRequest {
        model: "gpt-5.5".to_string(),
        system: Some("Answer in one sentence.".to_string()),
        input: "What is a hive?".to_string(),
        input_parts: None,
        output_schema: None,
        max_output_tokens: None,
        model_settings: None,
    })
    .await?;
println!("{}", response.content);
```

`output_schema: Some(OutputSchemaSpec::new(name, schema, strict)?)` asks for structured JSON; the
answer is checked against the schema.

### Writing a tool

A tool an AI agent has is an `AgentTool`: it declares one `ToolCard` and nothing else
([docs/agent-tools-v1.md](../../docs/agent-tools-v1.md) T2). The card says what the tool does,
when to use it, its limits, when it is present, its input and output as JSON schemas, and its
error codes.

```rust
use std::sync::Arc;

use async_trait::async_trait;
use fluxbee_ai_sdk::{AgentTool, FunctionToolRegistry, ToolCard, ToolErrorCode};
use serde_json::{json, Value};

struct HiveName;

#[async_trait]
impl AgentTool for HiveName {
    fn card() -> ToolCard {
        ToolCard {
            name: "hive_name".to_string(),
            summary: "Say which hive this node runs on.".to_string(),
            when_to_use: "When the user asks where the agent runs.".to_string(),
            limits: vec!["Only the hive's name, nothing about its nodes.".to_string()],
            present_when: "always".to_string(),
            input: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            output: json!({
                "description": "`{hive}`, the hive's name.",
                "type": "object",
                "properties": {"hive": {"type": "string"}}
            }),
            errors: vec![ToolErrorCode::new("no_hive", "The node has no hive.")],
        }
    }

    async fn call(&self, _arguments: Value) -> fluxbee_ai_sdk::Result<Value> {
        Ok(json!({"hive": "motherbee"}))
    }
}

let mut tools = FunctionToolRegistry::new();
tools.register(Arc::new(HiveName))?; // an empty or duplicate name is refused
```

- **The model receives the card** (`ToolCard::model_definition`): the summary, `When to use:`, the
  limits, `Returns:` with the output schema's `description`, and the input schema. Provider APIs
  take only a name, a description and the input; `present_when` and the error codes stay out.
- **The same card** is the runtime's tool catalog (`ToolCatalog`, generated into
  [docs/reference/agent-tools.json](../../docs/reference/agent-tools.json)) and its `NODE_HELP`
  answer. `ToolCard::validate` lists what a card is missing.
- **The rendered description fits in `TOOL_DESCRIPTION_MAX_CHARS` (1,024 characters):** OpenAI
  refuses a longer one with 400 `string_above_max_length`, and `ToolCard::validate` reports it. The
  descriptions inside the input schema do not count, so the rules of one argument go there.
- **Every `AgentTool` is a `FunctionTool`** whose definition is rendered from its card. A SY node's
  own tools (Archi's, SY.admin's executor's, the frontdesk's `ilk_register`) implement
  `FunctionTool` directly, with a hand-written `FunctionToolDefinition`.
- **Errors go back to the model.** A tool that returns `Err`, or a call to an unknown tool, becomes
  a tool result with `is_error: true`, and the loop continues. A failure the model should act on
  is a result `{"status": "error", "error_code", "message", "retryable"}` with a code of its card.
- **Providers of several tools** implement `FunctionToolProvider`, as the thread-state tools do.

### Testing without a provider

- **`MockLlmClient`** implements `LlmClient` with queued responses (`with_responses`,
  `push_response`, `take_requests`).
- **For a tool loop**, implement `FunctionCallingModel` on a test type, as
  `tests/immediate_memory.rs` does.
- **An `AiAccount` on `UsageRecorder::disabled()`** records nothing.

## Usage records: who pays for each call

Every model call leaves a usage record charged to a tenant. The record goes to the node's router
stream under `storage.usage`, and SY.storage keeps it in `llm_usage`
([docs/router-stream-v1.md §7](../../docs/router-stream-v1.md)). That is why both factories require an
`AiAccount`.

- **`UsageRecorder::start(dispatcher)`:** call it once per process, inside the Tokio runtime, with the
  node's `Arc<RouterDispatcher>`.
  - A task appends each record with the dispatcher's current sender, so it follows reconnections.
  - It holds up to 1,024 records (`USAGE_RECORDER_QUEUE`). Past that it drops them and counts the
    drops (`stats()`).
  - A failed append is logged in the node's journal. It is never returned to the caller.
- **`UsageRecorder::disabled()`** records nothing: unit tests, and tools without a router.
- **`AiAccount::charge(recorder, node_name, tenant, source)`:** `node_name` is the spending node's full
  L2 name. `tenant` pays, for the reason `source` gives:

  | `TenantSource` | Used by |
  | --- | --- |
  | `Node` | a tenant's node, paying its own tenant |
  | `Agent` | SY.cognition, with the tenant of the communication's agent |
  | `Case` | SY.frontdesk.gov, with the tenant of the case |
  | `Root` | `AiAccount::root(recorder, node_name)`: SY.architect, SY.admin's executor |
  | `FallbackRoot` | set by the SDK when `tenant` is `None` or empty: the root tenant pays |

- **Builders:** `with_node_ilk`, `with_counterpart` (the ILK the call serves), `with_trace`,
  `with_thread`, `with_work(UsageWork { .. })`. All are optional, and a blank value is left out.
- **One account per operation:** its trace, thread and counterpart are those of the work the call
  serves. Clone the recorder, not an old account.

What is recorded:

- **Every 2xx answer:** one record, queued before the answer is checked, because a truncated or
  invalid answer still cost. Its `outcome` is `ok`, `truncated`, `refused` or `unreadable`.
- **A call dropped while its request is outstanding** (a caller's timeout): `abandoned`, without
  tokens.
- **Non-2xx answers and transport errors:** no record. Of a call's retries, on either provider, only
  the attempt that answered is recorded.
- **The counts, normalized across providers:** `uncached_input`, `cache_read`, `cache_write`,
  `output` (reasoning included), `reasoning` (OpenAI only), plus the provider's raw usage object.

SY.storage checks every record. A node outside `SY.*` is charged to its own tenant as identity knows
it, whatever the record claims; a record that claims another tenant is stored with the node's tenant
and counted as a mismatch. For a node, the meaningful account is `TenantSource::Node` with its own
tenant (`FLUXBEE_NODE_TENANT_ID`, read by `fluxbee_sdk::read_self_tenant_from_env()`).

## Cognition: what reaches an AI node

Cognition belongs to the communication: the thread between an interlocutor and the agent that serves
it, `(thread_id, agent ILK)` ([docs/router-stream-v1.md §6](../../docs/router-stream-v1.md)).

**On the message:**

- **`meta.thread_id`:** the conversation's thread. ai.generic answers a `user` message without one
  with an `invalid_payload` error.
- **`meta.memory_package`:** set by the agent's router when it delivers a message with a `thread_id`
  to an `AI.*` node and SY.cognition has already built the memory of that communication. The router
  takes it from its hive's memory region, for each destination, and drops any package the sender put
  in. It carries the communication's memories, the feelings of the person at the other end, the
  news of the people in the conversation (version 5), and the last turns, each naming its writer;
  a WF's relay between people names whom it was said to (`to_via`, and `to` when the message names
  the person). ai.generic renders it as a text block in front of the user input, and tells the
  model to take the news into account and never repeat them, and that a line between other people
  was not said to it.
- **No sequence number:** SY.cognition keeps the order of a communication with its own turn count.

**Not on the message:** cognition's state (contexts, reasons, cooccurrences, scopes, memories,
feelings, episodes) lives in SY.cognition's own file on its hive, and the message log (`turns`) in
SY.storage. A node reads neither.

So, in an AI node:

- use `meta.memory_package` for conversational context, and `meta.thread_id` as conversation
  metadata;
- keep hard state keyed by `src_ilk`, and no immediate memory: the package is the agent's memory
  (FINDINGS A-133);
- do not read the memory region (`jsr-memory-<hive>`) or PostgreSQL.

## Immediate memory

For continuity between turns, call `run_with_input(...)` with a `FunctionRunInput`. Its
`ImmediateConversationMemory` takes:

- `summary` (a `ConversationSummary`);
- `recent_interactions`;
- `active_operations`;
- `thread_id`, as conversation metadata;
- `scope_id`, which in SY.frontdesk.gov is the sender's `src_ilk`.

SY.architect uses it, and SY.frontdesk.gov keeps it by `src_ilk`, off in its baked config.
ai.generic no longer has it: an agent's memory is cognition's package, per conversation (FINDINGS
A-133).

```rust
use fluxbee_ai_sdk::{
    ConversationSummary, FunctionRunInput, ImmediateConversationMemory, ImmediateInteraction,
    ImmediateInteractionKind, ImmediateOperation, ImmediateRole,
};

let input = FunctionRunInput {
    immediate_memory: Some(ImmediateConversationMemory {
        thread_id: msg.meta.thread_id.clone(),
        scope_id: msg.meta.src_ilk.clone(),
        summary: Some(ConversationSummary {
            goal: Some("Provision worker1".to_string()),
            current_focus: Some("Review the add_hive result".to_string()),
            decisions: vec!["Mutations require an explicit CONFIRM".to_string()],
            confirmed_facts: vec![],
            open_questions: vec!["Whether add_hive already completed".to_string()],
        }),
        recent_interactions: vec![
            ImmediateInteraction {
                role: ImmediateRole::User,
                kind: ImmediateInteractionKind::Text,
                content: "create hive worker1".to_string(),
            },
            ImmediateInteraction {
                role: ImmediateRole::Assistant,
                kind: ImmediateInteractionKind::Text,
                content: "Hive creation prepared. Reply CONFIRM to execute.".to_string(),
            },
        ],
        active_operations: vec![ImmediateOperation {
            operation_id: "op-1".to_string(),
            resource_scope: Some("hive:worker1".to_string()),
            origin_thread_id: msg.meta.thread_id.clone(),
            origin_session_id: None,
            scope_id: None,
            action: "add_hive".to_string(),
            target: Some("worker1".to_string()),
            status: "timeout_unknown".to_string(),
            summary: "Inspect before retrying".to_string(),
            created_at_ms: None,
            updated_at_ms: None,
        }],
    }),
    ..FunctionRunInput::new("confirm the previous hive operation")
};

let result = runner.run_with_input(model.as_ref(), &tools, input).await?;
```

The runner sends, in this order:

1. the system prompt (the model's `system`);
2. the conversation summary;
3. the recent interactions: the last 10, each cut at 1,200 characters;
4. the active operations: up to 8, open ones first;
5. the current input: `current_user_parts` when set, as they are; else `current_user_message`, cut
   at 1,200 characters like the interactions.

### Refreshing the summary

The summary is the caller's state. The SDK does not refresh it on every turn. To refresh it
explicitly:

```rust
use fluxbee_ai_sdk::{refresh_conversation_summary, SummaryRefreshConfig, SummaryRefreshInput};

let llm = create_llm_client(AiProvider::OpenAi, api_key, None, account);
let refreshed = refresh_conversation_summary(
    llm.as_ref(),
    SummaryRefreshConfig {
        model: "gpt-5.5".to_string(),
        system_prompt: None,
        model_settings: None,
    },
    SummaryRefreshInput {
        thread_id: msg.meta.thread_id.clone(),
        scope_id: msg.meta.src_ilk.clone(),
        existing_summary: current_summary,
        recent_interactions,
        active_operations,
    },
)
.await?;
```

The helper:

- makes one plain call, which leaves its usage record like any other;
- asks for strict JSON;
- reads `existing_summary`, the recent interactions (up to 12) and the active operations (up to 8);
- returns a normalized `ConversationSummary`.

It does no advanced semantic compression; that belongs to cognition.

## Thread-state tools

`ThreadStateToolsProvider::new(store, src_ilk)` registers `thread_state_get`, `thread_state_put`
and `thread_state_delete` over a `ThreadStateStore` (`LanceDbThreadStateStore`), bound to one record:
the sender's. ai.generic builds it with the message's `src_ilk`. The frontdesk's tools are its own
(agent-tools-v1 T10): it registers `ThreadStateGetTool` and `ThreadStatePutTool` alone, because a
registered case ends saved as `completed` and is never deleted by the model.

- **The tools always read and write that record,** whatever key the model passes: the model never
  reaches another person's state. The input still asks for a non-empty `state_key`, and a call
  that passes the legacy `thread_id` argument is refused.
- **A put replaces the whole record.** `ttl_seconds` is stored with it, but nothing expires it.
- **Their cards** are the first three of [the tool catalog](../../docs/reference/agent-tools.md).

## A Digital Executive's capabilities

The conscious of a Digital Executive reaches the ED's capabilities, a WF at each one's door, through
one base tool (docs/digital-executive-v1-stage-3.md §5, §6, §6.1; `src/capabilities.rs`).

- **Which capabilities** is identity's (`capabilities_of`): the ILKs of the node's hive's identity
  SHM whose `work_role` is `capability` and whose `works_for` is the ED, or that work for nobody and
  are of the tenant of the conscious's own ILK (a capability of every ED of that tenant). Each one's
  `handler_node` is its door's node name, the name the model asks it by.
- **`ask_capability`** (`AskCapabilityTool::new(directory, ed, conversation)`, its card in
  [the tool catalog](../../docs/reference/agent-tools.md)). The node keeps one
  `CapabilityDirectory::new(router, node_name, self_ilk)` and makes the tool per turn with the ED
  it speaks as then (`RuntimeLoad::speaks_as_person`, None while identity does not confirm it, and
  the tool then answers `no_capabilities`) and the turn's conversation.
  - Without `capability`, it lists them, each with its door's `WF_HELP` (`workflow_type`,
    `description`, `input_schema`, `actions`), asked in parallel within 10 s and kept until the
    identity region's sequence moves or the ED changes; a help that failed is asked again next
    time and listed with `help_error`.
  - With one (by its node name, in any case) and its `input`, it sends the door
    `CAPABILITY_REQUEST` by `send_system_rpc`, waiting up to 60 s, with `{request_id, ed_ilk,
    input, conversation}`. Its result is the door's `CAPABILITY_REQUEST_RESPONSE` payload naming
    the `capability`; a WF engine's own refusal `{ok: false, error, detail}` reads as `{status:
    "error", error_code, message}`; no answer is `capability_unavailable` (not `retryable` on a
    timeout, since the request may still run).
  - **The conversation is never the model's** (`CapabilityConversation::of_turn`): the turn's
    thread, its `src_ilk` as the person, the node it came through (`routing.src_l2_name`), the ICH
    it came by (`meta.ich`) and, from `meta.context.io`, its `channel` and whether its message takes
    an answer, as the IO wrote them; on a result's turn, the result's own. It holds no address and
    no way back: how an answer goes is the IO node's own datum (docs/ich-and-identifiers-v1.md §6.2,
    §11.3).
- **A result that comes later** is a `user` message from a door with
  `meta.context.capability_result` `{request_id, capability, status, result?, error_code?,
  message?, conversation}`. The runtime screens it as it takes it (`screen_capability_result`):
  - from one of the ED's capabilities, while identity confirms the ED, it runs as a turn in the
    person's conversation (its thread is the conversation's, its `capability` the sender's name),
    and the answer, an error one too, goes to the conversation's `io_node` with `dst_ilk` the
    person, the conversation's ICH as `meta.ich`, the thread, and the
    ED as `src_ilk`, never back to the door (`address_to_conversation`); it names no message it
    answers, so the node goes on from the conversation's last one;
  - one the runtime does not run now goes back to its door with `NOT_TAKEN` (`node_busy`, retryable),
    and the door sends it again (FINDINGS A-454): its queue full, the runtime stopping, the ED the config
    names not confirmed yet (the seconds after a restart), or identity not readable;
  - from any other sender, or to a node whose config names no ED, the field is taken out and the
    message runs as any other;
  - from one of them with a conversation that names no thread or no IO node, the message is neither run
    nor answered, since a door never gets an answer from the conscious. Each case is a log line.
  - `capability_result_of` reads the result a handler sees, and `capability_result_prompt_block`
    renders it for the model, its result's JSON cut at 8 KiB. The case it lands in is in the turn's
    cases block (`cases_turn_block`, [its cases](#a-digital-executives-cases-files-and-place)).
- **An action for a registered person only** (docs/registration-by-capability-v1.md §5.5;
  `src/registration.rs`, `src/no_answer.rs`).
  - **The request carries `sender_name`** beside its conversation: the name the medium showed for
    the turn's writer (`AskCapabilityTool::shown_as`, one line, 120 characters at most). A result's
    conversation has the field taken out (`result_conversation`), so no case and no task keeps it.
  - **A door's `REGISTRATION_REQUIRED` holds the turn's answer.** The tool, built with
    `.holding(turn_answer)`, calls `TurnAnswer::hold_for_registration`; the node then ends the turn
    with no answer (`held_for_registration`), whatever the model wrote. Nothing records the held
    text. `PERSON_REQUIRED` holds nothing. Each refusal's result carries a `note` that says what
    it means for the turn, and the turn's capabilities block (`capabilities_prompt_block`) says
    what a `requires_registration` action is when one is listed; the card's description has no
    room for either (`TOOL_DESCRIPTION_MAX_CHARS`).
  - **`registration_result`,** the frontdesk's word of how a registration ended, is screened as it
    is taken (`screen_registration_result`, a `RegistrationScreen`):
    - not from `FRONTDESK_NODE` (`SY.frontdesk.gov@motherbee`, the sender the router stamps): its
      key and its name are taken out, and the message runs as any other;
    - the frontdesk's, while identity does not confirm the ED yet: `NOT_TAKEN`, and the frontdesk
      sends it again;
    - for another ED, unreadable, or with a conversation that names no thread or no `IO.*` node:
      dropped, with a log line;
    - `not_registered` with the reason `wrote_elsewhere`, in the conversation the person was asked
      in (`RegistrationResult::runs_no_turn`): kept, no turn;
    - any other: a turn in the conversation it names, answered to its `io_node` as a capability's
      later result is, never to the frontdesk.
  - `registration_result_of` reads it for a handler, and `registration_result_prompt_block` renders
    it for the model: what was asked, that the earlier answer was not sent, how it ended, and what
    is the model's to do.

## A Digital Executive's own files

The conscious of a Digital Executive keeps two files of its ED's, on its own node's disk
(docs/digital-executive-v1-memory.md §2, §4, §5, §6; `src/own_files.rs`, `src/own_files_tools.rs`).

- **`OwnFiles::new(dir)`** over the node's own directory, the one that holds its `config.json`: the
  node keeps one, with its one lock for both files, and shares it with its tools and its
  `CONFIG_SET`.
  - **The names are fixed** (`OwnFile`: `MEMORY.md`, what lasts; `EVENTS.md`, the short term), and
    the store builds the path. An absent file reads as empty, and the first change makes it.
  - **Bounds** (`MEMORY_FILE_BOUND`, 12 KiB; `EVENTS_FILE_BOUND`, 48 KiB), measured as a message
    carries the text (`own_file_size`: its JSON string without the quotes, so a quote, a
    backslash, a newline or a tab counts twice); together within half a frame. From
    `OWN_FILE_NEAR_BOUND_PERCENT` (80) of its bound, `OwnFile::near_bound` says a turn's block
    should give the file's size.
  - **`read(file)`** gives an `OwnFileState`: its text, its size, its bound and its hash
    (`own_file_hash`, `sha256:<hex>` of its bytes); `to_json()` is `{text, bytes, bound, hash}`.
    A read takes no lock: a write renames a whole new file over the old one.
  - **`change(file, &OwnFileChange)`**, under the lock, on the file as it is then: `Add {text,
    under}` (at the file's end, or at the end of the section under that heading, after its last
    line that is not blank; a missing heading is made at the file's end), `Replace {old, new}` or
    `Remove {old}` (`old` exactly once, overlaps counted; a removed whole line takes its line end).
    It gives the file as written, or an `OwnFileRefusal` with nothing written: `too_large` (the
    sizes; a change that leaves a file past its bound no larger than it was is let through, so a
    file written past it by hand can still shrink), `not_found`, `not_unique`, `invalid_text` (a
    control character other than newline and tab). An `add` with no text or an empty `old` is an
    error.
  - **`write_whole(file, text, base_hash)`**, under the lock, only while the file's hash is still
    `base_hash` (`FILE_CHANGED` with the current hash otherwise), within its bound.
  - **Each write** goes to a new file in the same directory, synced, and renamed over the old one:
    a crash leaves the old file or the new one. No earlier versions are kept.
  - **The ED's zone** (docs/digital-executive-v1-tasks.md §2.1; `src/ed_time.rs`): the node hands
    the store its settings' `timezone` (its person's document's, or its personality asset's) with
    `set_zone(node_name, timezone)`, as its definition loads and again as it changes; the same one
    again changes nothing. `EVENTS.md` is dated in it,
    the zone written beside each date (`events_stamp`: `2026-11-30 12:25
    (America/Argentina/Buenos_Aires)`), and `zone()` gives it to the node for the turn's time and
    the tasks. `EdZone::named` takes an IANA name as the database spells it (`chrono-tz`, compiled
    into the binary, so no call is made per turn); none, or one that is no IANA name, is
    `EdZone::UTC`, written `(UTC)`, with a WARN. The store dates in UTC until the node hands a zone.
    `EdZone::now_line` is the turn's `Now: Monday 2026-11-30 12:25
    (America/Argentina/Buenos_Aires).`, and `instant_of` reads `YYYY-MM-DD HH:MM` on the zone's
    clock: a time the clock passes twice is its first, one it skips is `LocalTimeError::Skipped`.
- **The tools** (`OwnFilesToolsProvider::new(files, node_name, ed)`, their cards in [the tool
  catalog](../../docs/reference/agent-tools.md)): `own_file_read {file}` and `own_file_edit {file,
  change}`, the change `{"add": {text, under?}}`, `{"replace": {old, new}}` or `{"remove":
  {old}}`. The node makes them per turn as it makes `ask_capability`, with the ED its runtime
  confirms then (`RuntimeLoad::speaks_as_person`); with None they answer `not_confirmed`. The model
  names only the file, `MEMORY.md` or `EVENTS.md`; any other name is `unknown_file`, and no answer
  carries a path. Each `too_large`, from a tool or from a node's `CONFIG_SET`, is a WARN that names
  the ED and the file (`warn_own_file_too_large`).
- **What the ED has open** is its cases since 0.1.200 ([its
  cases](#a-digital-executives-cases-files-and-place)): `EVENTS.md` keeps what happened that matters,
  for the short term, and has no `[open]` or `[closed]` lines; their block (`open_events_block`, A-458)
  is gone.

## A Digital Executive's tasks

The conscious of a Digital Executive keeps a to-do of its own, each task a SY.timer one-shot of the
conscious (docs/digital-executive-v1-tasks.md §3; `src/tasks.rs`, `src/tasks_tools.rs`).

Since 0.1.200 a task is an alarm of one of the ED's cases ([its
cases](#a-digital-executives-cases-files-and-place), docs/digital-executive-v1-cases.md §3.4).

- **A task** (`Task`): its id (`TaskId`, `t` and five of a-z and 2-7, drawn at random), its due time
  (its timer's `fire_at_utc_ms`) and its payload (`TaskPayload`: `what`, `set_at_utc_ms`, `zone` and
  `conversation`; `read` passes over the `for` and `to` an older task has). Its timer's `client_ref`
  is `task:<id>`, its `metadata` the mark `{"kind": "task", "schema": 1}` (`task_mark`,
  `is_task_mark`), its missed policy `fire`. Bounds: `TASK_WHAT_MAX_CHARS` (1,000),
  `TASK_OUTCOME_MAX_CHARS` (200), `TASK_DUE_MIN` (a minute) to `TASK_DUE_MAX` (366 days),
  `TASK_PENDING_MAX` (10,000, SY.timer's per owner), `TASK_LIST_SHOWN` (50).
- **Its template** (`Task::render(zone, case)`), listed or due: `Task t7k2qm · due Fri 2026-12-04
  09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25`, `What: …`, each value on one
  line, and `Case: …`, the case it is an alarm of.
- **Where it was set** is never the model's (`TurnOrigin::of_turn(msg)`, `src/turn_origin.rs`,
  shared by the tasks and the cases): the turn's conversation (`CapabilityConversation::of_turn`),
  with the ICH it came by, its medium's type and whether it takes an answer, as the IO
  wrote them. On a task's own turn, `TurnOrigin::of_task(task)`, which carries the
  task too (`due`). A conversation its answer goes into names a thread and an IO node; any other
  reads as none. `Task::answer_can_go` says whether the answer can reach a person: such a
  conversation, one that takes an answer (`takes_answer`).
- **The tools** (`TaskToolsProvider::new(timers, cases, ed, zone, origin, files)`, their cards in
  [the tool catalog](../../docs/reference/agent-tools.md)): `task_add {due, what, case?, files?,
  forward?}`, `task_list {}`, `task_close {task, outcome}` and `task_move {task, due}`. The node
  keeps one `TaskTimers::new(router, node_name)`, which reaches SY.timer of its hive with
  fluxbee-sdk's `TimerClient` over the node's dispatcher, and makes the tools per turn as it makes
  the own-file tools, with the ED its runtime confirms then (None: `not_confirmed`), the store's
  zone, the turn's origin and its files. They reach only timers marked as tasks. Refusals:
  `invalid_due`, `too_soon`, `too_far`, `too_long`, `limit`, `not_found` and `timer_unavailable`
  (SY.timer did not answer; `retryable` when asking again may help); `task_add` adds its case's
  (`no_such_case`, `too_many_cases`, `cases_unavailable`), `not_forwardable` and those of `files`.
  An id a pending timer holds is drawn again. In the turn a task is due in, its timer has fired:
  `task_move` of that task (the origin's `due`) sets it again, a new one-shot under its id, its
  payload as it was.
- **Writing first** is `case_write`'s since 0.1.200 ([its
  cases](#a-digital-executives-cases-files-and-place)). `src/write_first.rs` finds for it the ED's
  mailbox (`mailbox_of`, the IO node that owns the ED's mail address) and whom `to` names
  (`resolve_to`) in identity's entries, and opens the conversation through the mailbox
  (`open_conversation`, `CONVERSATION_OPEN`, waited up to `OPEN_WAIT`, 60 s). An address nobody
  holds goes only as the turn's message wrote it (`TurnOrigin::written`).
- **What the ED sees of them:** its cases' block, the map of its open cases with each one's next
  alarm (`cases_turn_block`). The pending tasks' block (`pending_tasks_block`, FINDINGS A-408) is
  gone since 0.1.200, and the same person's other work is `case_open`'s `same_person`, their open
  cases.
- **When it is due** (§3.4): `task_fire_of(msg, node_name)` reads a `TIMER_FIRED` from SY.timer of
  the node's hive, by the name the router stamps, marked as a task; `task_due_prompt_block(task,
  case, zone, now)` is the task's block in its turn (the template, how late past a minute, whether
  the answer goes to that conversation, by `answer_can_go`), its case first and whole in the turn's
  cases block; `build_task_answer(fire, payload)` is the turn's answer, a `user` message on the
  fire's trace, which the runtime sends into the task's conversation (below).

## A Digital Executive's cases, files and place

What an ED carries between people, the files of its turn, the other EDs and its place in its legal
entity. Each has its design doc, which the code follows; this is where each lives.

- **Its cases** (since 0.1.200, docs/digital-executive-v1-cases.md): the work it carries between
  people, each with its people, conversations, log and alarms (its tasks). The registry is
  `src/cases.rs`, `cases.db` in the node's own directory (`CASES_FILE_NAME`); the tools and the
  turn's block are `src/cases_tools.rs`: `case_open`, `case_write` (writing first, and now),
  `case_tell`, `case_note`, `case_read`, `case_close` and `case_pass`, and `cases_turn_block`, what
  a turn reads of its cases.
- **The files of a turn** (docs/digital-executive-v1-files.md; `src/turn_files.rs`): `TurnFiles`,
  those the agent made, those of the message it answers, those its alarm keeps and those a
  capability returned. `case_write`, `case_tell` and `task_add` name them in `files`. One not in
  the hive's blob yet is waited for, 20 s at most (`FILES_WAIT`), and refused `file_not_here` if it
  does not come; one past the 30 days the blob keeps a file is `file_gone` (since 0.1.216, A-500).
- **Between EDs** (docs/digital-executive-v1-layer-3.md, step 3; `src/between_eds.rs`): another
  ED's message, its kind and the case reference it carries (`between_eds_prompt_block`), and a
  case passed to its owner (`case_pass`).
- **Its place** (docs/digital-executive-v1-layer-3.md §8 and §14; `src/org_chart.rs`): its legal
  entity's positions and who fills each, read from identity's shared memory (`OrgChart`), shown in
  each turn (`place_block`), asked with `org_chart`; a capability's responsibilities and who
  approves beyond their limits (`beyond_capability_limits`, step 4).

## A message an ED leaves unanswered

What a turn writes goes to the person. So that an ED with nothing to say does not write that it has
nothing to say, its conscious has a tool that ends the turn with nothing sent (since 0.1.192, FINDINGS
A-457; `src/no_answer.rs`).

- **`no_answer {why}`** (`NoAnswerTool::new(answer)`, its card in [the tool
  catalog](../../docs/reference/agent-tools.md)). The node makes it per turn with the turn's
  `TurnAnswer`, on every turn of an ED's conscious, so the tools are the same on each and the provider's
  cache holds them. `why` is for the node's log, 200 characters at most. One of fewer than 20 gives no
  reason: it is what a model writes when it calls the tool by mistake (since 0.1.193, A-464). The tool
  then answers `no_reason`, nothing is left out, and the model writes its answer or gives the reason.
- **`TurnAnswer`** (`of_turn(msg)`, `of_task(task)`) says where the turn's answer goes:
  - **to a person** who wrote through an IO node: it can be left out;
  - **to someone who waits for it:** a WF that asked, a message that names its answer's form
    (`response_envelope`), the person of a capability's result or of a due task. The tool then answers
    `answer_expected`, which says who waits, and nothing is left out;
  - **to no one:** a notice's, and a due task's with no conversation an answer can reach.
- **What the node does with it:** once `left_out()` gives why, the node sends nothing, whatever the
  model wrote, made or failed at after that, and logs why. `may_be_none()` says whether the turn may
  end with nothing to send: a node that asks its model again for a text does not ask then.

## Writing an AI node

- **Implement `AiNode`:** `on_message(&self, msg) -> Result<Option<Message>>`. Return the reply built
  with `build_reply_message_runtime_src(&msg, payload)`; the runtime fills in `routing.src`.
- **Its control plane:** `control_request(&msg, node_name, verbs)` says whether to run a control
  verb (`ControlRequest::Run`), refuse it (`Refuse`, with the reason) or leave the message to the
  node (`Other`). A verb runs only as the router's authority gate delivers it, a `system` message
  with the verb in its own case, and only from the node that sends it today
  (`control_caller_authorized`): `CONFIG_GET` and `CONFIG_SET` from SY.admin@motherbee,
  `NODE_STATUS_GET` and `NODE_HELP` from the orchestrator of the node's hive, `PING` and `STATUS`
  from either. ai.generic and the frontdesk answer a refusal with `unauthorized`.
- **What it never answers:** `is_infrastructure_message(&msg)`, checked first, says the message is
  a notice or a reply: one the router made, without `src_l2_name` (`UNREACHABLE`,
  `TTL_EXCEEDED`), or one named as a notice or a reply (`HELLO`, `ANNOUNCE`, `WITHDRAW`, any
  `*_RESPONSE`, `NOT_TAKEN`, an error answer `<msg>.error`).
  `note_infrastructure_message(node_name, &msg)` logs it, a router notice as a WARN with its
  reason: the first of each notice and reason at once, then at most one every 10 s, with how many
  came since (`notices`; the ones between are debug lines), since a node that answers at the rate
  messages come (`ai_runtime_busy`, below) may get as many back. An answer to the router's notice
  would go to the router's own UUID, and the two would bounce it forever (FINDINGS A-112). SY.timer
  and the WF engine leave the same ones unanswered (FINDINGS A-218), SY.timer a `NOT_TAKEN` and a
  `<msg>.error` since 0.1.141.
- **A `NOT_TAKEN`** (since 0.1.142, FINDINGS A-339; before, ai.generic and the frontdesk answered it
  `unknown_system_msg`, as they did a `<msg>.error`) says a node took nowhere a message this one
  sent on its trace, most often its answer: a WF whose queue is full (`node_busy`, since 0.1.141,
  for any answer) or that cannot use its store (`unavailable`, for an answer with a name; an answer
  without one, an agent's usual answer, gets nothing back from it). Nothing of that message ran
  there. It is a WARN as a router notice is, at the same rate, *a message this node sent was not
  taken*, which names the node (`refused_by`), the `reason`, whether the same message sent again may
  be taken (`retryable`; one without it, from a node before 0.1.141, is not) and the `detail`. Word
  that passes of an answer the runtime sent does not get here: the runtime sends that answer again
  (below).
- **Nor SY.vault's broadcast of a secret's change:** `is_vault_secret_changed(&msg)`
  (`VAULT_SECRET_CHANGED`, a `system` message) is an event, which SY.vault takes no answer to. The
  frontdesk reads its key again on it; ai.generic, which asks SY.vault for its key at each turn,
  leaves it alone (since 0.1.142, FINDINGS A-325: it used to answer each one
  `unknown_system_msg`).
- **A tap copy never reaches it:** the runtime takes no message with `meta.via_tap` to
  `on_message` and answers none (`ignored_tap_copy`, FINDINGS A-248), whatever its kind; nor does
  a copy take a worker or a place in the queue (below). Each copy is a debug line and counts in
  `tap_copies_ignored`, in the runtime's periodic `ai runtime metrics` line (every 30 s by
  default), which shows at info. A copy is another node's message, which a router sends a tap's
  target to be observed: it keeps the original sender, so an answer would go to that sender.
- **Nor does a notice** (docs/digital-executive-v1-stage-4.md §4), but on a confirmed ED's
  conscious: a `user` message whose `meta.context.io.notice` is an object with a non-empty string
  `kind` (`copy`, `machine`, `bounce`, `loop_bound`, or any other) and an optional `detail`, which
  an IO node sets on what the agent is to keep and not answer: a mail its ED was only copied on, a
  machine's, a bounce, one past the loop bound. It is checked after the tap copy and before a
  capability's result is screened (`kept_notice`), and what the agent makes of it goes to no one; an
  INFO line names its kind and its thread. The router copied it to cognition
  as it delivered it, as every turn with a thread, so the agent finds it in the thread's history
  when someone asks it there later. `notice: null`, or none, runs as before; so does a `notice` of
  another shape, with a WARN.
  - **Run, its answer dropped:** a `copy`, a `machine` or a `bounce` while the person the config
    names (`RuntimeConfig::speaks_as`) is confirmed by identity
    (docs/digital-executive-v1-memory.md §7): an LLM turn, so the ED notes what matters, on a
    worker or in the queue like any turn. With the queue full it is dropped with an INFO line,
    never refused `ai_runtime_busy`; while the runtime stops it is given back so, as any turn is, and
    its IO sends it again (below). `process_one` drops whatever the handler answers, an error
    too, with an INFO line that names the kind, the thread and the answer's size: nothing is sent,
    so no trace has an entry of it, and cognition never gets it as said.
  - **Kept, never run:** a `loop_bound` (the bound is there to stop a loop), a kind the runtime
    does not know, and every notice on any other node or while the person is not confirmed: no
    handler, no model, no worker and no place in the queue.
- **A task's fire** (docs/digital-executive-v1-tasks.md §3.4, §9) is the one `system` message that
  may be an LLM turn: a `TIMER_FIRED` from SY.timer of the node's hive marked as a task
  (`task_fire_of`), to a node whose config names the person it speaks as
  (`RuntimeConfig::speaks_as`). It is checked after the notices and before a capability's result.
  - **While identity confirms the person,** it takes a worker or waits in the queue like any turn.
    `process_one` sends the handler's answer into the task's conversation, as a capability's
    result's (`address_to_conversation`), stamped as the ED. A task set in no conversation sends
    nothing (an INFO line); one whose conversation takes no answer, or whose turn gave no
    `user` answer that is no error, sends nothing either, with a WARN: a promise to a person not
    kept.
  - **With the queue full, while the runtime stops, or while identity does not confirm the person
    yet** (the seconds after a restart), it is answered `NOT_TAKEN` (`node_busy`, retryable) on its
    trace, to SY.timer, from
    the direct lane, and never run: SY.timer sends the fire again after 5, 10, 20 and 40 s, then
    each minute, for up to an hour (`timer_fire_lost` past it). Past the full queue it counts as a
    refused turn (`turns_refused`).
  - **A task lost** is a WARN that names the ED, the task, its due time, its trace and why: a
    `NOT_TAKEN` the full direct lane could not send (SY.timer then takes the fire as delivered), a
    fire that had waited 25 s or more for a worker when the runtime's stop began and found none by its
    end, and an answer that cannot reach its person.
  - **Any other `TIMER_FIRED`,** and a task's fire on any other node, is control traffic, as
    before (`runs_without_model` does not see the exception, which depends on the node's config).
- **Run it:** `NodeRuntime::new(dispatcher, node).run_until(RuntimeConfig::default(), asked)`,
  which ends what it has in hand once `asked` does (the stop, below), or `run_with_config(config)`,
  which has no stop; `.with_load(load)` before either hands it a `RuntimeLoad` the node keeps for its
  status (below).
  - The runtime drains the dispatcher's `AI_RUNTIME_CHANNEL` (`"incoming"`). Declare that channel in
    the dispatcher's profile:
    `.command_channel(AI_RUNTIME_CHANNEL).post_pending_rule(RouteMatch::Any, RouteTarget::Command(AI_RUNTIME_CHANNEL))`.
  - `RuntimeConfig::default()` gives 4 workers, a queue of 128 and `DEFAULT_HANDLER_TIMEOUT`
    (47 min) per LLM turn: a whole tool loop, `DEFAULT_MAX_TURNS` (8) model turns plus one more when
    it ended with no text, each bounded by `MODEL_CALL_TIMEOUT`, and 2 min for its tools. Beside
    them, 64 places for what runs without the model (`DEFAULT_DIRECT_CAPACITY`), 8 of them at most
    for its `user` messages (`DEFAULT_DIRECT_USER_CAPACITY`), and 30 s for each
    (`DEFAULT_DIRECT_HANDLER_TIMEOUT`).
  - **Two lanes** (since 0.1.136, FINDINGS A-257). The runtime reads each message as it comes,
    however busy its workers are, and places it:
    - **What runs without the model** (`runs_without_model`) starts at once on the direct lane,
      beside the workers:
      - any `system` or `admin` message, which ai.generic and the frontdesk take to their control
        plane, never to the model (`NODE_STATUS_GET`, `NODE_HELP`, `CONFIG_GET`, `CONFIG_SET`,
        `VAULT_SECRET_CHANGED`, a notice or a reply);
      - the frontdesk's handoff, a `user` message from an IO node, marked `frontdesk_handoff` (its
        `meta.msg` and its payload's `type`) and whose payload parses as gov-common's
        `FrontdeskHandoffPayload`, which the frontdesk runs in code while the IO node waits for
        the answer (io.api 10 s, IO.cloud 20 s). A marked payload that does not parse (a field of
        the wrong type) is a conversation's turn at the frontdesk, which calls the model, so it is
        an LLM turn here (`tests/frontdesk_handoff_contract.rs` holds the runtime's copy to
        gov-common's).
    - **A known limit:** that rule is the runtime's, the same for every node on it. ai.generic,
      which has no handoff path, runs its model for a handoff with a thread, on the direct lane:
      up to 8 at once beside the 4 workers, each cut at 30 s (`ai_runtime_timeout`, maybe after
      billed model calls). No IO node sends an agent a handoff unless it is set to (io.api's
      `frontdesk_target` may name any node). FINDINGS A-257 plans an `AiNode` method by which each
      node says what it answers without its model: by default only `system` and `admin`
      messages, which ai.generic keeps.
    - Up to `direct_capacity` run at once, each within `direct_handler_timeout` (30 s: no sender
      waits longer; SY.admin waits 25 s for a node's `CONFIG_RESPONSE`, within its action's 30 s).
      A `system` or `admin` message may take any of those places; the `user` ones, the handoffs
      and the `ai_runtime_busy` answers, at most `direct_user_capacity`, so a burst of handoffs
      held by a slow SY.identity never takes the places of the status and config requests, and
      SY.identity gets the registrations of at most 8 handoffs at once (4 before, when they ran
      on the workers).
    - A message that finds every place it may take taken is dropped, neither run nor answered, as
      a `system` request whose handler fails: its caller's own timeout reports it. A handoff is
      dropped too rather than answered with an error: io.api reports `frontdesk_unavailable`
      either way, and an IO.cloud before 0.1.137 takes any error answer for the frontdesk's
      refusal (`FRONTDESK_REJECTED`), its timeout for `FRONTDESK_UNAVAILABLE`. From 0.1.137
      IO.cloud answers `FRONTDESK_UNAVAILABLE` for an error marked `retryable` (FINDINGS A-293),
      so once every motherbee runs it, an `ai_runtime_busy` answer to a dropped handoff would
      reach Fluxbee Cloud as that code at once, not after IO.cloud's 20 s. Whether it gets one is
      left to the AI SDK's next change (FINDINGS A-257).
    - **Everything else is an LLM turn:** a conversation's turn, a WF's message. It takes one of
      the `worker_pool_size` workers, in the order turns came, as before; up to `queue_capacity`
      wait for one. One more is refused and never run: it is answered at once with
      `ai_runtime_busy` (`retryable: true`: it never ran), sent from the direct lane in one of its
      `user` places, and its entry in the message's trace names the refusal (`busy`). When those
      places are all taken, the answer is not sent either. A capability's result gets `NOT_TAKEN` to
      its door instead (above).
    - So a status request or a handoff never waits behind an LLM turn, nothing waits without a
      bound, and with a free worker each message runs as it comes, as before. A `user` message the
      node answers in code that the runtime cannot tell apart (the frontdesk's case of the root
      tenant, a turn to an agent that is not configured, a handoff from a node that is no IO node)
      is a turn.
    - A config change runs on the direct lane, so it applies to the turns still waiting for a
      worker; a turn that has started keeps the config it read.
    - Each one turned away counts in the `ai runtime metrics` line (`turns_refused`,
      `direct_dropped`, `busy_answers_dropped`, beside `turns_queued`, `turns_waiting`,
      `turns_running` and `direct_running`). A WARN line names it at once (`ai runtime refused an
      LLM turn without running it`, `ai runtime dropped a message, neither run nor answered`, `ai
      runtime sent no ai_runtime_busy answer to a refused LLM turn`), then at most one every 10 s
      with how many since (`refused`, `dropped`); the metrics loop names the end of a burst that
      no later one would.
  - **The load, for the node's status** (since 0.1.142, FINDINGS A-290): a node makes a
    `RuntimeLoad`, keeps a clone and hands it to its runtime (`NodeRuntime::with_load`); its
    `NODE_STATUS_GET` answer calls `load.add_to_status(&mut payload)` on fluxbee-sdk's managed
    answer (`build_node_status_response_payload`). Since A-257 a node answers its status at once
    however busy, so a jammed node no longer shows by a status that times out; this is how it
    shows.
    - `extensions.ai_runtime`, a `RuntimeLoadSnapshot`: `state` (`serving`, or `saturated` while
      the runtime turned work away in its last window: an LLM turn refused `ai_runtime_busy`, a
      message dropped from the direct lane, a busy answer not sent), `window_s` (the
      `metrics_log_interval`, 30 s by default), `last_turned_away_ms_ago`, `model_workers` and
      `model_workers_busy`, `turns_waiting` and `queue_capacity`, `direct_capacity` and
      `direct_running`, and since the runtime started `turns_refused`, `direct_dropped`,
      `busy_answers_dropped` and `replies_too_large`.
    - While it is `saturated`, a `HEALTHY` node reads `DEGRADED`, with `last_error`
      `{code: "ai_runtime_saturated", message}` (the message says when it last turned work away,
      the bounds, and the counts), as io.web reports its port; `window_s` after the last refusal
      it reads `HEALTHY` again, whatever still waits. A node `DEGRADED` by its config keeps its
      config's `last_error`. The orchestrator's `get_node_status` passes `health_state`,
      `last_error` and `extensions` on.
    - `RuntimeLoad::snapshot()` is `None` until the runtime runs, and `add_to_status` then adds
      nothing.
    - `extensions.speaks_as`, only when the config names a person the agent speaks as (below):
      `{ilk, confirmed, reason}`, `reason` while not confirmed. `RuntimeLoad::add_to_status` adds
      it; a node that builds its status from `snapshot()` adds `RuntimeLoad::speaks_as()` with
      `SpeaksAsStatus::add_to_status`. It never changes `health_state`: a conscious just born is
      not confirmed until its relation is set in identity.
  - **The person it speaks as** (docs/digital-executive-v1-stage-2.md §6.1, `src/speaks_as.rs`):
    `RuntimeConfig::speaks_as`, an `ilk:<uuid>`, which the node sets at boot from its config (a
    Digital Executive's ILK, for its conscious). The SDK reads no config key for it.
    - **Confirmed by identity, never by the config alone:** the agent's own ILK's entry
      (`self_ilk_id`) in its hive's identity SHM has `works_for` equal to `speaks_as` and
      `work_role` `conscious` (`confirm_speaks_as`). The runtime reads that entry once before it
      takes its first message, every second until the person is confirmed and every 10 s from then
      on (`SPEAKS_AS_CHECK_INTERVAL`, ai.generic's definition poll's default), and keeps the outcome
      where each reply reads it. An entry that could not be read, as while SY.identity writes the
      region, says nothing: a confirmed person stays, and the entry is read again in a second (since
      0.1.194, FINDINGS A-467).
    - **While confirmed,** a solution reply with no `src_ilk` carries the person (below).
    - **While not,** every reply is as without a person; a WARN names the node, the person and why
      (`the agent does not speak as the person its config names`), at most once a minute, and the
      status says why. An INFO line names the moment it is confirmed.
    - **With no person** (unset or blank), the runtime reads nothing and nothing changes.
  - A handler runs once. When it returns an error, runs out of time (its lane's) or is cut by the
    runtime's stop it may already have called a model (billed) or a tool that acts, so the runtime
    never runs it again: a conversational message or a handoff gets an error reply (`ai_runtime_error`,
    `ai_runtime_timeout` or `ai_runtime_stopped`, `retryable: false`); a `system` or `admin` request
    gets none, and its caller's own timeout reports it.
  - **The stop** (since 0.1.192, FINDINGS A-454): a process that ended at once took with it the turns
    that ran and those that waited. `run_until` stops once `asked` ends, for which a node gives
    `fluxbee_sdk::stop::asked()` (SIGTERM, as systemd tells it, or ctrl-c), and what it has in hand
    ends first, 20 s at most (`fluxbee_sdk::stop::STOP_LIMIT`).
    - **The turns that run end and are answered,** and those that wait take the workers that free up.
      Control traffic and handoffs are served as ever.
    - **A new turn is given back,** to be sent again: `ai_runtime_busy` to its sender, for a notice too;
      `NOT_TAKEN` (`node_busy`) to SY.timer for a task's fire and to its door for a capability's result.
      So does a fire that waits for a worker, as the stop begins: SY.timer takes one with no answer in
      30 s as delivered. Cognition takes a turn refused with `ai_runtime_busy` out of its thread's
      history, so the same message sent again is in it once.
    - **Past the 20 s** the turns that wait are given back the same way, and one that runs is cut
      (`ai_runtime_stopped`).
    - Then it says goodbye to the router, and `run_until` returns once the router read all it sent.
    - ai.generic stops so. SY.frontdesk.gov, on `run_with_config`, ends at once, as before.
  - **An answer that did not reach its node goes again** (since 0.1.192, FINDINGS A-454;
    `src/sent_answers.rs`). The router keeps no message: one to a node that is down comes back to its
    sender as word of it.
    - The runtime keeps each answer it sends to a conversation's or a WF's message, for an hour from its
      last try (15 min until 0.1.194) and 512 at most. On word that passes
      (`fluxbee_sdk::delivery::Undelivered`: the router's `NODE_NOT_FOUND` and the like, or a retryable
      `NOT_TAKEN` from the node it went to) the answer goes again after 5, 10, 20 and 40 s, then each
      minute, for an hour. A WARN names each try, and its trace entry adds `resent`.
    - An IO whose channel's server does not take the answer for the moment gives it back so (`not_sent`,
      since 0.1.195, FINDINGS A-459), maybe minutes later: it sends one at a time.
    - With the router's link down an answer waits until it is back: the SDK would take it, and drop it
      as it reconnects.
    - Past the hour, or when the process ends first, the answer is lost, with an ERROR that names its
      trace and whom it went to. It is kept in memory alone.
    - **The node is told of one that will not go again:** `AiNode::on_lost(lost, why)`, which by
      default does nothing. It is called for a message the node sent that its node refused for good (a
      `NOT_TAKEN` that is not retryable, as an IO's `not_allowed`) or did not take within the hour; a
      process that ends first tells nobody. SY.frontdesk.gov ends so a registration whose question
      never reached its person
      ([registration-by-capability-v1](../../docs/registration-by-capability-v1.md) §6, detail 3).
    - A control reply is not kept: its requester reports its own timeout.
    - **Not covered:** a crash in the middle of a turn, and what is sent in the instant a connection
      ends.
  - **A reply over the frame limit fails its message alone** (since 0.1.142, FINDINGS A-294), as
    the WF engine, SY.wf-rules, SY.timer and SY.admin treat an answer too large to send: the SDK's
    sender refuses a frame over 128 KiB before it goes (`NodeError::MessageTooLarge`), and the
    runtime goes on with every other message. Its requester gets the same reply with an error in
    place of its payload, `ai_runtime_reply_too_large` (`retryable: false`: the message ran and may
    have done its work), named `<msg>.error`, without the evaluation of the answer that did not go,
    and its trace entry adds `reply_too_large`. A reply to a `system` or `admin` request gets
    nothing in its place: its sender reports its own timeout. When the error is too large as well
    (the request's `meta.context`, which a reply carries, is what is too large), nothing reaches
    the requester. Each counts in `replies_too_large`, and a WARN names it (`ai runtime could not
    send a reply: it is larger than a message may carry`), at once and then at most one every 10 s
    with how many since. Before, the error stopped the runtime and the node's process with it,
    cutting every turn in flight.
  - A task that ends with an error the runtime does not go on after (a handler that panicked)
    stops it, and no waiting turn starts then.
  - Only the write of a reply is retried (`RuntimeConfig::write_retry`): a send that timed out or
    was refused never queued it, so a reply cannot go out twice.
- **A reply goes from the agent to whoever spoke:**
  - its `dst_ilk` is the incoming `src_ilk`;
  - its `src_ilk` is the agent's own ILK (`RuntimeConfig::self_ilk_id`, read from
    `FLUXBEE_NODE_ILK_ID` by default), or, on a solution reply, the person its config names
    (`RuntimeConfig::speaks_as`) while identity confirms it; never one copied from the message,
    so never the human's. A control reply keeps the agent's own ILK, a reply whose node set its
    `src_ilk` keeps it, and the writer (`meta.context.writer`) stays the agent;
  - it keeps `thread_id` and drops `memory_package`;
  - it never carries `via_tap`, which only the router sets, on its copies;
  - its `meta.context` is the request's without `thread_id`, `src_ilk`, `response_envelope`, a WF's
    block (`wf`) and an `evaluation`, and without `final_response_contract` unless
    `ReplyContextOptions` keeps it.
- **A response contract** (`meta.context.response_envelope`, `json_object_v1`):
  `resolve_response_envelope_contract` reads it as a `ResponseContract`, its `output_schema` for the
  model and, when the contract names one, its `text_field`, a required `string` property.
  `ResponseContract::answer` turns the model's output into the answer: without `text_field`, the
  output as it is; with it, that field's value as the text and the whole object, checked against
  the schema, as the evaluation, which `set_reply_evaluation` puts in the reply's
  `meta.context.evaluation`. An output that is not that object is `InvalidStructuredOutput`.
- **A WF's menu** (`meta.context.wf.menu`,
  [docs/wf-orchestration-v1.md §5.3.6](../../docs/wf-orchestration-v1.md#536-the-build-design-and-the-gate)):
  `resolve_message_contract` reads the contract a message asks its answer under, a
  `MessageContract`: its menu, or its response contract. A message with both is
  `ConflictingContracts`.
  - `MenuContract::from_value` checks a menu again with wfcel's limits (`InvalidMenu`, naming the
    field) and adds `none`, with its param `reason`, last.
  - `MenuContract::prompt` is the menu as the model reads it, at the end of the WF's block: the
    help, the options with their params, and the line that gives the answer's shape. A menu has no
    `output_schema`, so the system prompt stays the role.
  - `MenuContract::answer` takes the object in the model's output, as a structured call does, and
    checks it: an option of the menu or `none`, each of its params with its type, a string
    `reply`. The answer's text is the `reply`, and its evaluation the checked
    `{reply, option, params}`, without the params the option does not declare. Anything else is
    `InvalidStructuredOutput`: `not_json`, `unknown_option:<x>`, `missing_param:<p>` or
    `type_mismatch:<p>:<type>`.
- **Input and output helpers:**
  - `resolve_model_input_from_payload_with_options` reads a `text/v1` payload, its `content_ref` and
    its attachments, each made an `AttachmentContent`: text, an image, a document, the text of a
    Word document or an Excel workbook (`Converted`, FINDINGS A-504), or the reason the model does
    not get it. Only the payload and its `content_ref` can fail, never an attachment (FINDINGS
    A-451);
  - `build_model_user_content_parts` turns them into text, image and document parts, with a line of
    text for a file the model does not get. Each provider's client does the same with a document of
    a type it does not take;
  - a file the provider refuses for what it holds (a PDF with a password) becomes that line too, and
    the request is asked again: by `FunctionCallingRunner` in a tool loop, whose later turns leave it
    out as well, and by the client of `create_llm_client` in a plain call;
  - `build_text_response` and `build_ai_behavior_response` build the reply payload, with artifacts.

## References

- [`fluxbee-sdk`](../fluxbee_sdk/README.md): connecting a node, the protocol, blobs, the admin
  gateway.
- [docs/router-stream-v1.md](../../docs/router-stream-v1.md): §6 cognition per communication, §7
  usage records.
- [docs/immediate-conversation-memory-spec.md](../../docs/immediate-conversation-memory-spec.md).
- [docs/ai-nodes-deploy-runbook.md](../../docs/ai-nodes-deploy-runbook.md): running an `ai.generic`
  node.
