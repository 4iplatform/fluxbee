//! Shared doors, SY.admin's side (docs/edge-ingress-spec-v6.md §18.4, §18.12): a channel's door is
//! one public address of the edge that a provider calls for the whole channel and that the edge
//! hands to every IO node of it.
//!
//! - **Asking**, `externalize { channel }`, by two callers. A node of the channel
//!   (`IO.<channel>.*`) asks for its own channel's door, and names the channel alone: the door is
//!   built from the contract that node declares (`CONFIG_GET`, asked of it once) on the
//!   installation's public edge. The operator asks for any channel's and may name the edge
//!   (`edge_node`): the door is built from a running node of the channel. For both SY.admin reads
//!   or mints the door's key, builds the edge's row and opens it (`EDGE_OPEN_URL`). Every ask
//!   builds the row again and keeps the address.
//! - **A greeting's token**, when the contract names one: the operator's ask mints it and shows it
//!   once. A node's ask mints none, since nobody would see it: with none held yet it is refused
//!   (`DOOR_TOKEN_NOT_SET`) until the operator has opened the door.
//! - **Closing**, `unexternalize { channel }`, the operator alone: the edge closes the door by its
//!   channel, and the door's two vault entries go with it.
//! - **One at a time**: an open and a close hold `AdminContext::channel_door_lock` for their whole
//!   work, so many nodes of a channel that start together wait their turn.
//! - **Reading**, `get_channel_door { channel }`: whether the public edge has the channel's door
//!   open, and its address, asked of the edge's list and of no vault entry.
//! - **Its vault entries**, both in the root tenant and named by the channel and the edge's hive,
//!   never by the key (SY.vault's change notice names a key to every node, FINDINGS A-567):
//!   the key, SY.admin's own, so a door asked for again keeps its address, an edge reinstalled
//!   included; and the token, the edge's, which SY.admin writes and never reads back. The admin
//!   API neither reads nor writes either ([`refuse_door_secret_access`]).
//!
//! Nothing here names a provider: what a provider needs is in the node's contract
//! (`fluxbee_sdk::shared_door`). No log line holds a door's key or its token.

use std::time::Duration;

use serde_json::{json, Value};

use fluxbee_sdk::mesh::is_valid_hive_id;
use fluxbee_sdk::protocol::{
    MSG_EDGE_CLOSE_URL, MSG_EDGE_CLOSE_URL_RESPONSE, MSG_EDGE_LIST_URLS,
    MSG_EDGE_LIST_URLS_RESPONSE, MSG_EDGE_OPEN_URL, MSG_EDGE_OPEN_URL_RESPONSE,
};
use fluxbee_sdk::shared_door::{self, DoorDeclaration};
use fluxbee_sdk::{
    RouterDispatcher, DEFAULT_ROOT_TENANT_ID, MSG_VAULT_GET, MSG_VAULT_GET_METADATA,
    MSG_VAULT_GET_METADATA_RESPONSE, MSG_VAULT_GET_RESPONSE,
};

use super::ed_mailbox::{vault_call, vault_delete, vault_put};
use super::{
    handle_inventory_http, mint_entry_token, no_answer_detail, payload_error_code,
    payload_error_detail, payload_is_ok, resolve_public_edge_node, send_system_request_with_meta,
    AdminContext, InternalAdminDispatchResult,
};

const EXTERNALIZE: &str = "externalize";
const UNEXTERNALIZE: &str = "unexternalize";
const GET_CHANNEL_DOOR: &str = "get_channel_door";

/// The resource type of a door's key in the vault.
const KEY_RESOURCE_TYPE: &str = "edge_door_key";
/// The resource type of a door's greeting token, as an endpoint's bearer.
const TOKEN_RESOURCE_TYPE: &str = "bearer_token";
/// A node's answer to the read of its contract.
const CONTRACT_TIMEOUT: Duration = Duration::from_secs(5);
/// The edge's answer to an open, a close or its list.
const EDGE_TIMEOUT: Duration = Duration::from_secs(15);
/// At most this many running nodes of the channel are asked for their contract: the first that
/// answers is the one the row is built from.
const MAX_NODES_ASKED: usize = 3;

/// Whether an `externalize` or an `unexternalize` asks for a channel's shared door (it names a
/// `channel`) and not for the channel one node owns (it names an `ich`).
pub(crate) fn names_a_channel(params: &Value) -> bool {
    params.get("channel").is_some()
}

/// Why SY.admin does not do it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    http_status: u16,
    code: &'static str,
    detail: String,
}

impl Refusal {
    fn new(http_status: u16, code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            http_status,
            code,
            detail: detail.into(),
        }
    }

    fn invalid(detail: impl Into<String>) -> Self {
        Self::new(400, "INVALID_REQUEST", detail)
    }

    /// The vault did not answer, or refused: nothing was opened, ask again.
    fn vault(detail: String) -> Self {
        Self::new(503, "VAULT_UNAVAILABLE", detail)
    }

    /// The installation's public edge cannot be told, as a page's publish says it.
    fn no_public_edge(detail: String) -> Self {
        Self::new(502, "EDGE_NOT_CONFIGURED", detail)
    }
}

fn answer(action: &str, result: Result<Value, Refusal>) -> InternalAdminDispatchResult {
    match result {
        Ok(payload) => InternalAdminDispatchResult {
            http_status: 200,
            envelope: json!({ "status": "ok", "action": action, "payload": payload }),
        },
        Err(refusal) => InternalAdminDispatchResult {
            http_status: refusal.http_status,
            envelope: json!({
                "status": "error",
                "action": action,
                "payload": Value::Null,
                "error_code": refusal.code,
                "error_detail": refusal.detail,
            }),
        },
    }
}

/// What is asked: a channel's door on an edge, and by whom.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ask {
    channel: String,
    edge_node: String,
    edge_hive: String,
    /// The node that asks for its own channel's door, by its whole name; `None` when the operator
    /// asks.
    node: Option<String>,
}

/// A channel's name in an ask: the middle of its nodes' names.
fn channel_named(fields: &serde_json::Map<String, Value>) -> Option<&str> {
    fields
        .get("channel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|channel| shared_door::channel_name_ok(channel))
}

fn no_channel_named() -> Refusal {
    Refusal::invalid(
        "channel is the middle of its nodes' names (slack for the nodes named IO.slack.*): \
         lower-case letters, digits and '-'",
    )
}

impl Ask {
    /// Who asks and what it names. A node of the channel asks for its own channel's door, names
    /// the channel alone and closes none. The operator names the channel and, when the door is
    /// not the installation's public edge's, the edge. The family, the greeting and the headers
    /// come from the contract, the key and the token from SY.admin. `public_edge` tells the
    /// installation's public edge when the ask names none.
    fn from_params(
        action: &str,
        params: &Value,
        caller_l2_name: Option<&str>,
        public_edge: &dyn Fn() -> Result<String, String>,
    ) -> Result<Self, Refusal> {
        let fields = params
            .as_object()
            .ok_or_else(|| Refusal::invalid(format!("{action} takes a JSON object")))?;
        let channel = channel_named(fields);
        let node = caller_l2_name.map(str::trim);
        if let Some(node) = node {
            let name = node.rsplit_once('@').map_or(node, |(name, _)| name);
            // With no channel read yet, any IO node goes on to be told what a channel's name is.
            let its_own = action == EXTERNALIZE
                && channel.map_or(name.starts_with("IO."), |channel| {
                    shared_door::node_is_of_channel(name, channel)
                });
            if !its_own {
                return Err(Refusal::new(
                    403,
                    "UNAUTHORIZED",
                    "over the mesh a channel's shared door is asked for by a node of that channel \
                     alone (IO.<channel>.*), for its own channel: opening another's and closing \
                     any are the operator's",
                ));
            }
        }
        let takes: &[&str] = match node {
            Some(_) => &["channel"],
            None => &["channel", "edge_node"],
        };
        if let Some(extra) = fields.keys().find(|name| !takes.contains(&name.as_str())) {
            return Err(Refusal::invalid(match node {
                Some(_) => format!(
                    "a node's {action} of its channel's door takes channel alone (got {extra}): \
                     the door opens on the installation's public edge, and what it answers and \
                     hands inward comes from the node's own contract"
                ),
                None => format!(
                    "{action} of a channel's door takes channel and, to name another edge than \
                     the installation's public one, edge_node (got {extra}): what the door \
                     answers and hands inward comes from the contract of the channel's node"
                ),
            }));
        }
        let channel = channel.ok_or_else(no_channel_named)?;
        // The edge's hive is part of the names of the door's vault entries, and a vault key holds
        // no upper case.
        let hive_of = |edge: &str| {
            edge.strip_prefix("SY.edge@")
                .filter(|hive| {
                    is_valid_hive_id(hive) && !hive.bytes().any(|b| b.is_ascii_uppercase())
                })
                .map(str::to_string)
        };
        let (edge_node, edge_hive) = match fields.get("edge_node") {
            None | Some(Value::Null) => {
                let edge = public_edge().map_err(|why| {
                    Refusal::no_public_edge(format!(
                        "the installation's public edge cannot be told: {why}"
                    ))
                })?;
                let hive = hive_of(&edge).ok_or_else(|| {
                    Refusal::no_public_edge(format!(
                        "the installation's public edge, {edge}, is no SY.edge@<hive> with its \
                         hive in lower case"
                    ))
                })?;
                (edge, hive)
            }
            Some(named) => {
                let edge = named.as_str().map(str::trim).unwrap_or_default();
                let hive = hive_of(edge).ok_or_else(|| {
                    Refusal::invalid(format!(
                        "edge_node names an edge, SY.edge@<hive>, its hive in lower case (got \
                         {named})"
                    ))
                })?;
                (edge.to_string(), hive)
            }
        };
        Ok(Self {
            channel: channel.to_string(),
            edge_node,
            edge_hive,
            node: node.map(str::to_string),
        })
    }

    fn key_name(&self) -> String {
        shared_door::door_key_vault_key(&self.channel, &self.edge_hive)
    }

    fn token_name(&self) -> String {
        shared_door::door_token_vault_key(&self.channel, &self.edge_hive)
    }
}

/// What a node of the channel declares.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Declared {
    /// The node the row is built from.
    node: String,
    /// The version it says it runs, when it says one.
    runtime_version: Option<String>,
    family: String,
    door: DoorDeclaration,
}

/// The greeting token of this ask.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// The contract names none.
    None,
    /// The door had one: the edge keeps reading it, and SY.admin cannot read it back.
    Kept,
    /// Minted now: shown in this answer, once.
    Minted(String),
}

/// `externalize { channel }`, a node's for its own channel; `externalize { channel, edge_node? }`,
/// the operator's.
pub(crate) async fn open(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
    caller_l2_name: Option<&str>,
) -> InternalAdminDispatchResult {
    answer(
        EXTERNALIZE,
        open_door(ctx, client, params, caller_l2_name).await,
    )
}

/// `unexternalize { channel, edge_node? }`, the operator's.
pub(crate) async fn close(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
    caller_l2_name: Option<&str>,
) -> InternalAdminDispatchResult {
    answer(
        UNEXTERNALIZE,
        close_door(ctx, client, params, caller_l2_name).await,
    )
}

async fn open_door(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
    caller_l2_name: Option<&str>,
) -> Result<Value, Refusal> {
    let ask = Ask::from_params(EXTERNALIZE, params, caller_l2_name, &|| {
        resolve_public_edge_node(ctx)
    })?;
    // One door's open or close at a time: each reads the vault, writes it and asks the edge, and
    // every mesh command runs in its own task. An ask waits its turn here.
    let _turn = ctx.channel_door_lock.lock().await;
    let declared = match ask.node.as_deref() {
        Some(node) => declared_by_the_asker(client, node).await?,
        None => declared_by_a_running_node(ctx, client, &ask.channel).await?,
    };
    let names_a_token = declared.door.greeting.token.is_some();
    let (key, token) = if ask.node.is_some() {
        // A node's ask mints no token, so the token is settled first: a door that waits for the
        // operator leaves nothing in the vault.
        let token = door_token(ctx, client, &ask, names_a_token).await?;
        (door_key(ctx, client, &ask).await?, token)
    } else {
        let key = door_key(ctx, client, &ask).await?;
        let token = door_token(ctx, client, &ask, names_a_token).await?;
        (key, token)
    };
    let row = door_row(&ask, &key, &declared, &token);
    if let Err(refusal) = open_on_edge(client, &ask.edge_node, row).await {
        // A token minted now was shown to nobody: it goes, so the next ask mints one and shows it.
        if matches!(token, Token::Minted(_)) {
            if let Err(err) =
                vault_delete(ctx, client, &ask.token_name(), DEFAULT_ROOT_TENANT_ID).await
            {
                tracing::warn!(channel = %ask.channel, edge = %ask.edge_node, error = %err, "a door's token minted for an open the edge did not take could not be deleted");
            }
        }
        return Err(refusal);
    }
    tracing::info!(
        channel = %ask.channel,
        edge = %ask.edge_node,
        asked_by = ask.node.as_deref().unwrap_or("the operator"),
        built_from = %declared.node,
        family = %declared.family,
        "externalize: the edge opened the channel's shared door"
    );
    if ask.node.is_some() {
        // A node learns that its channel's door is open, and nothing of it: the address is the
        // operator's, Archi's and SY.deploy's to read (`get_channel_door`).
        return Ok(json!({ "channel": ask.channel, "open": true }));
    }
    Ok(open_answer(
        &ask,
        &key,
        &declared,
        &token,
        ctx.public_base_url.as_deref(),
    ))
}

async fn close_door(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
    caller_l2_name: Option<&str>,
) -> Result<Value, Refusal> {
    let ask = Ask::from_params(UNEXTERNALIZE, params, caller_l2_name, &|| {
        resolve_public_edge_node(ctx)
    })?;
    let _turn = ctx.channel_door_lock.lock().await;
    let closed = close_on_edge(client, &ask).await?;
    // The door is closed: its key and its token go with it. A door asked for again is a new one,
    // with a new address.
    let mut deleted = [false, false];
    for (slot, name) in [ask.key_name(), ask.token_name()].iter().enumerate() {
        deleted[slot] = vault_delete(ctx, client, name, DEFAULT_ROOT_TENANT_ID)
            .await
            .map_err(|err| {
                Refusal::vault(format!(
                    "the edge closed the door, and its vault entry {name} is still there: {err}. \
                     Ask again"
                ))
            })?;
    }
    tracing::info!(channel = %ask.channel, edge = %ask.edge_node, closed, "unexternalize: the edge closed the channel's shared door");
    Ok(json!({
        "channel": ask.channel,
        "edge_node": ask.edge_node,
        "closed": closed,
        "key_deleted": deleted[0],
        "token_deleted": deleted[1],
    }))
}

/// The running nodes of `channel` in an inventory's answer: each named `IO.<channel>.*`, seen
/// active by the routers, by its whole name, sorted.
fn running_nodes_of(inventory: &Value, channel: &str) -> Vec<String> {
    let mut nodes: Vec<String> = inventory
        .get("nodes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|node| node.get("status").and_then(Value::as_str) == Some("active"))
        .filter_map(|node| {
            let name = node.get("node_name").and_then(Value::as_str)?.trim();
            let (base, hive) = name.rsplit_once('@')?;
            (shared_door::node_is_of_channel(base, channel) && !hive.is_empty())
                .then(|| name.to_string())
        })
        .collect();
    nodes.sort_unstable();
    nodes.dedup();
    nodes
}

/// The door a running node of the channel declares: the first of them, by name, that answers the
/// read of its contract. With none running, or none that answers, or one that declares no door,
/// it says so.
async fn declared_by_a_running_node(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    channel: &str,
) -> Result<Declared, Refusal> {
    let unavailable = |detail: String| {
        Refusal::new(
            503,
            "INVENTORY_UNAVAILABLE",
            format!("the running nodes could not be read: {detail}"),
        )
    };
    let (status, body) = handle_inventory_http(ctx, client, json!({ "type": "IO" }))
        .await
        .map_err(|err| unavailable(err.to_string()))?;
    let body: Value = serde_json::from_str(&body).map_err(|err| unavailable(err.to_string()))?;
    if status != 200 {
        return Err(unavailable(
            payload_error_detail(&body).unwrap_or_else(|| format!("status {status}")),
        ));
    }
    let running = running_nodes_of(body.get("payload").unwrap_or(&Value::Null), channel);
    if running.is_empty() {
        return Err(Refusal::new(
            409,
            "NO_NODE_RUNNING",
            format!(
                "no node of the channel {channel} is running (none named IO.{channel}.* is \
                 connected): a door is built from the contract of a running node"
            ),
        ));
    }
    let mut silent = Vec::new();
    for node in running.iter().take(MAX_NODES_ASKED) {
        let contract = match contract_of(client, node).await {
            Ok(answer) => answer,
            Err(why) => {
                silent.push(format!("{node}: {why}"));
                continue;
            }
        };
        return declared_in_answer(node, &contract);
    }
    Err(Refusal::new(
        504,
        "NO_NODE_ANSWERED",
        format!(
            "no running node of the channel {channel} answered the read of its contract: {}",
            silent.join("; ")
        ),
    ))
}

/// The door the node that asks declares itself: one read of its contract, of that node alone.
async fn declared_by_the_asker(client: &RouterDispatcher, node: &str) -> Result<Declared, Refusal> {
    let contract = contract_of(client, node).await.map_err(|why| {
        Refusal::new(
            504,
            "NO_NODE_ANSWERED",
            format!(
                "{node} asked for its channel's door and did not answer the read of its \
                 contract: {why}"
            ),
        )
    })?;
    declared_in_answer(node, &contract)
}

/// What `node`'s answer to the read of its contract declares for a door.
fn declared_in_answer(node: &str, answer: &Value) -> Result<Declared, Refusal> {
    let (family, door) = answer
        .get("contract")
        .ok_or_else(|| "it answered no contract".to_string())
        .and_then(shared_door::declared_in)
        .map_err(|why| {
            Refusal::new(
                409,
                "NO_DOOR_DECLARED",
                format!("{node} cannot be behind a shared door: {why}"),
            )
        })?;
    Ok(Declared {
        node: node.to_string(),
        runtime_version: answer
            .get("runtime_version")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|version| !version.is_empty())
            .map(str::to_string),
        family,
        door,
    })
}

/// A node's answer to `CONFIG_GET`, as `node_control_config_get` asks it.
async fn contract_of(client: &RouterDispatcher, node: &str) -> Result<Value, String> {
    send_system_request_with_meta(
        client,
        node,
        "CONFIG_GET",
        "CONFIG_RESPONSE",
        json!({ "node_name": node }),
        16,
        None,
        None,
        Some("node_config_control".to_string()),
        Some("CONFIG_GET".to_string()),
        None,
        CONTRACT_TIMEOUT,
    )
    .await
    .map_err(|err| no_answer_detail(&err, CONTRACT_TIMEOUT))
}

fn vault_refusal(answer: &Value, what: &str) -> Refusal {
    Refusal::vault(format!(
        "SY.vault refused {what} ({}): {}",
        payload_error_code(answer).unwrap_or_else(|| "ERROR".to_string()),
        payload_error_detail(answer).unwrap_or_default()
    ))
}

fn key_not_found(answer: &Value) -> bool {
    payload_error_code(answer).as_deref() == Some("KEY_NOT_FOUND")
}

/// The door's key, the unguessable part of its address: the one this channel has on this edge,
/// from SY.admin's own vault entry, or one minted and stored now.
async fn door_key(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    ask: &Ask,
) -> Result<String, Refusal> {
    let name = ask.key_name();
    let held = vault_call(
        ctx,
        client,
        "vault_get",
        MSG_VAULT_GET,
        MSG_VAULT_GET_RESPONSE,
        json!({ "key": name }),
    )
    .await
    .map_err(Refusal::vault)?;
    if !key_not_found(&held) {
        if !payload_is_ok(&held) {
            return Err(vault_refusal(&held, &format!("the read of {name}")));
        }
        return held["value"]["secret"]
            .as_str()
            .filter(|key| !key.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                Refusal::new(
                    500,
                    "DOOR_KEY_UNUSABLE",
                    format!("the vault's {name} holds no key: close the door and ask for it again"),
                )
            });
    }
    let key = format!("door-{}", mint_entry_token());
    vault_put(
        ctx,
        client,
        &name,
        json!({ "secret": key }),
        json!({
            "tenant_id": DEFAULT_ROOT_TENANT_ID,
            "resource_type": KEY_RESOURCE_TYPE,
            "ilk": ctx.self_ilk_id,
            "description": format!(
                "the key of the {} channel's shared door on {}", ask.channel, ask.edge_node
            ),
        }),
    )
    .await
    .map_err(Refusal::vault)?;
    Ok(key)
}

/// The door's greeting token. With one declared: the one the door has stays, since the provider
/// holds it and SY.admin cannot read it back; with none yet, the operator's ask mints one and
/// stores it for the edge, and a node's ask is refused, since nobody would see the one minted.
/// With none declared, an entry an older contract left goes.
async fn door_token(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    ask: &Ask,
    declared: bool,
) -> Result<Token, Refusal> {
    let name = ask.token_name();
    if !declared {
        vault_delete(ctx, client, &name, DEFAULT_ROOT_TENANT_ID)
            .await
            .map_err(Refusal::vault)?;
        return Ok(Token::None);
    }
    let held = vault_call(
        ctx,
        client,
        "vault_get_metadata",
        MSG_VAULT_GET_METADATA,
        MSG_VAULT_GET_METADATA_RESPONSE,
        json!({ "key": name }),
    )
    .await
    .map_err(Refusal::vault)?;
    if !key_not_found(&held) {
        if !payload_is_ok(&held) {
            return Err(vault_refusal(
                &held,
                &format!("the read of {name}'s metadata"),
            ));
        }
        return Ok(Token::Kept);
    }
    if ask.node.is_some() {
        return Err(Refusal::new(
            409,
            "DOOR_TOKEN_NOT_SET",
            format!(
                "the {channel} channel's door greets its provider with a token, and it has none \
                 yet: the operator opens the door once (externalize of the channel {channel}), \
                 which mints the token and shows it to give to the provider. A node's ask opens \
                 the door from then on",
                channel = ask.channel
            ),
        ));
    }
    let token = mint_entry_token();
    vault_put(
        ctx,
        client,
        &name,
        json!({ "secret": token }),
        json!({
            "tenant_id": DEFAULT_ROOT_TENANT_ID,
            "resource_type": TOKEN_RESOURCE_TYPE,
            // The edge's own entry: the edge reads it as itself, and nobody else does.
            "ilk": fluxbee_sdk::deterministic_system_ilk_id(&ask.edge_node),
            "description": format!(
                "the greeting token of the {} channel's shared door on {}",
                ask.channel, ask.edge_node
            ),
        }),
    )
    .await
    .map_err(Refusal::vault)?;
    Ok(Token::Minted(token))
}

/// The edge's row of a door (`EDGE_OPEN_URL`): no owner, no auth of its own, the family of a call
/// and the door's data. The edge gives a door its methods and its pattern itself.
fn door_row(ask: &Ask, key: &str, declared: &Declared, token: &Token) -> Value {
    let token_ref = (!matches!(token, Token::None)).then(|| ask.token_name());
    json!({
        "ich": key,
        "owner_l2_name": "",
        "inbound_family": declared.family,
        "auth_mode": "public",
        "shared_door": {
            "channel": ask.channel,
            "greeting": declared.door.greeting,
            "headers": declared.door.headers,
            "token_ref": token_ref,
        },
    })
}

async fn open_on_edge(
    client: &RouterDispatcher,
    edge_node: &str,
    row: Value,
) -> Result<(), Refusal> {
    let answer = send_system_request_with_meta(
        client,
        edge_node,
        MSG_EDGE_OPEN_URL,
        MSG_EDGE_OPEN_URL_RESPONSE,
        row,
        16,
        None,
        None,
        Some(edge_node.to_string()),
        None,
        None,
        EDGE_TIMEOUT,
    )
    .await
    .map_err(|err| {
        Refusal::new(
            502,
            "EDGE_UNREACHABLE",
            format!(
                "{edge_node} did not answer the open: {}",
                no_answer_detail(&err, EDGE_TIMEOUT)
            ),
        )
    })?;
    if answer.get("status").and_then(Value::as_str) == Some("ok") {
        return Ok(());
    }
    Err(Refusal::new(
        502,
        "EDGE_REFUSED",
        format!(
            "{edge_node} did not open the door: {}",
            answer
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("it gave no reason")
        ),
    ))
}

/// Whether the edge had the channel's door, which it closed. An edge that does not answer keeps
/// it: nothing is deleted, and the close is asked again.
async fn close_on_edge(client: &RouterDispatcher, ask: &Ask) -> Result<bool, Refusal> {
    let answer = send_system_request_with_meta(
        client,
        &ask.edge_node,
        MSG_EDGE_CLOSE_URL,
        MSG_EDGE_CLOSE_URL_RESPONSE,
        json!({ "channel": ask.channel }),
        16,
        None,
        None,
        Some(ask.edge_node.clone()),
        None,
        None,
        EDGE_TIMEOUT,
    )
    .await
    .map_err(|err| {
        Refusal::new(
            502,
            "EDGE_UNREACHABLE",
            format!(
                "{} did not answer the close, and the door's vault entries stay: {}",
                ask.edge_node,
                no_answer_detail(&err, EDGE_TIMEOUT)
            ),
        )
    })?;
    if answer.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(Refusal::new(
            502,
            "EDGE_REFUSED",
            format!(
                "{} did not close the door: {}",
                ask.edge_node,
                answer
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("it gave no reason")
            ),
        ));
    }
    Ok(answer
        .get("closed")
        .and_then(Value::as_bool)
        .unwrap_or(false))
}

/// `get_channel_door { channel }`: whether the installation's public edge has the channel's door
/// open, and its address.
pub(crate) async fn read(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    answer(GET_CHANNEL_DOOR, read_door(ctx, client, params).await)
}

async fn read_door(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> Result<Value, Refusal> {
    let fields = params
        .as_object()
        .ok_or_else(|| Refusal::invalid(format!("{GET_CHANNEL_DOOR} takes a JSON object")))?;
    if let Some(extra) = fields.keys().find(|name| name.as_str() != "channel") {
        return Err(Refusal::invalid(format!(
            "{GET_CHANNEL_DOOR} takes channel alone (got {extra}): it reads the installation's \
             public edge"
        )));
    }
    let channel = channel_named(fields).ok_or_else(no_channel_named)?;
    let edge_node = resolve_public_edge_node(ctx).map_err(|why| {
        Refusal::no_public_edge(format!(
            "the installation's public edge cannot be told: {why}"
        ))
    })?;
    let rows = listed_by_edge(client, &edge_node).await?;
    Ok(read_answer(
        channel,
        &edge_node,
        &rows,
        ctx.public_base_url.as_deref(),
    ))
}

/// The rows the edge has open (`EDGE_LIST_URLS`).
async fn listed_by_edge(client: &RouterDispatcher, edge_node: &str) -> Result<Vec<Value>, Refusal> {
    let answer = send_system_request_with_meta(
        client,
        edge_node,
        MSG_EDGE_LIST_URLS,
        MSG_EDGE_LIST_URLS_RESPONSE,
        json!({}),
        16,
        None,
        None,
        Some(edge_node.to_string()),
        None,
        None,
        EDGE_TIMEOUT,
    )
    .await
    .map_err(|err| {
        Refusal::new(
            502,
            "EDGE_UNREACHABLE",
            format!(
                "{edge_node} did not answer the read of its doors: {}",
                no_answer_detail(&err, EDGE_TIMEOUT)
            ),
        )
    })?;
    if answer.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(Refusal::new(
            502,
            "EDGE_REFUSED",
            format!(
                "{edge_node} did not list its doors: {}",
                answer
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("it gave no reason")
            ),
        ));
    }
    Ok(answer
        .get("channels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// What the read says of `channel`'s door among the edge's rows: open with its address, or not
/// open. The address is the one a provider is given: whoever reads it is trusted with it.
fn read_answer(
    channel: &str,
    edge_node: &str,
    rows: &[Value],
    public_base_url: Option<&str>,
) -> Value {
    let path = rows
        .iter()
        .find(|row| row["shared_door"]["channel"].as_str() == Some(channel))
        .and_then(|row| row["ich"].as_str())
        .filter(|key| !key.is_empty())
        .map(|key| format!("/e/{key}"));
    json!({
        "channel": channel,
        "edge_node": edge_node,
        "open": path.is_some(),
        "public_url": path
            .as_ref()
            .and_then(|path| public_base_url.map(|base| format!("{base}{path}"))),
        "url": path,
    })
}

/// What the operator gets: the address to give the provider, what the door was built from, and
/// the greeting's token when one was minted now, this once (`token` reads as a secret's name: the
/// run log redacts it and Archi shows it once).
fn open_answer(
    ask: &Ask,
    key: &str,
    declared: &Declared,
    token: &Token,
    public_base_url: Option<&str>,
) -> Value {
    let path = format!("/e/{key}");
    let minted = match token {
        Token::Minted(token) => Some(token.as_str()),
        _ => None,
    };
    json!({
        "channel": ask.channel,
        "edge_node": ask.edge_node,
        "url": path,
        "public_url": public_base_url.map(|base| format!("{base}{path}")),
        "family": declared.family,
        "pattern": shared_door::door_pattern(&ask.channel),
        "headers": declared.door.headers,
        "greeting": {
            "method": declared.door.greeting.method,
            "in": declared.door.greeting.place,
        },
        "built_from": {
            "node": declared.node,
            "runtime_version": declared.runtime_version,
        },
        "token": minted,
        "token_kept": matches!(token, Token::Kept),
    })
}

/// The admin API (the operator, the executor, Archi, Cloud) neither reads nor writes a door's two
/// vault entries: `externalize` writes them and `unexternalize` deletes them. `403 RESERVED_KEY`
/// before anything reaches SY.vault. Their metadata stays readable, and the operator still
/// deletes one a removed edge left behind.
pub(crate) fn refuse_door_secret_access(action: &str, payload: &Value) -> Option<(u16, String)> {
    if !matches!(
        action,
        "vault_put" | "vault_get" | "vault_assign" | "vault_rotate" | "vault_rollback"
    ) {
        return None;
    }
    let key = payload.get("key").and_then(Value::as_str)?;
    if !key
        .trim()
        .to_ascii_lowercase()
        .starts_with(shared_door::DOOR_VAULT_KEY_PREFIX)
    {
        return None;
    }
    Some((
        403,
        json!({
            "status": "error",
            "action": action,
            "payload": Value::Null,
            "error_code": "RESERVED_KEY",
            "error_detail": format!(
                "{key} is an entry of a channel's shared door: externalize writes it and \
                 unexternalize deletes it, the admin API neither reads nor writes it"
            ),
        })
        .to_string(),
    ))
}

#[cfg(test)]
#[path = "doors_tests.rs"]
mod tests;
