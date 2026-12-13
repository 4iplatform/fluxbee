//! SY.cloud's requests to SY.identity: the temporary person a `register_human` provisions
//! (`provision_ilk`, `ILK_PROVISION`), and its own door channel on its own system ILK
//! (`ensure_own_ich`, `ILK_ADD_CHANNEL` then `ICH_SET_ENABLED`).

use std::sync::Arc;
use std::time::Duration;

use fluxbee_sdk::protocol::{
    Destination, Message as WireMessage, Meta, Routing, MSG_TTL_EXCEEDED, MSG_UNREACHABLE,
    SYSTEM_KIND,
};
use fluxbee_sdk::{
    stable_ich_id, PendingMatcher, RouteMatch, RouterDispatcher, RpcError, RpcRequestLabels,
    MSG_ICH_SET_ENABLED, MSG_ICH_SET_ENABLED_RESPONSE, MSG_ILK_ADD_CHANNEL, MSG_ILK_PROVISION,
    MSG_ILK_PROVISION_RESPONSE,
};
use thiserror::Error;

const MSG_ILK_ADD_CHANNEL_RESPONSE: &str = "ILK_ADD_CHANNEL_RESPONSE";

/// Why a request to SY.identity got no answer to use.
#[derive(Debug, Error)]
pub enum IdentityError {
    #[error("timeout")]
    Timeout,
    #[error("unavailable")]
    Unavailable,
    #[error("other: {0}")]
    Other(String),
}

/// Where the requests go, and how long each waits.
#[derive(Debug, Clone)]
pub struct IdentityProvisionConfig {
    pub target: String,
    pub timeout: Duration,
}

/// A person to provision: their channel and the scope it lives in (the seed of its ICH id), the
/// tenant they are charged to, and their ILK type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionInput {
    pub channel_type: String,
    pub address: String,
    pub scope: String,
    pub tenant_id: String,
    pub ilk_type: String,
    /// A Fluxbee Cloud registration's phone, for identity to check before it creates anything
    /// (FINDINGS A-495); None for any other provision.
    pub phone: Option<String>,
}

/// What ILK_PROVISION answered: the ILK, whether it was created now, its registration status and
/// the tenant it is charged to (docs/ilk-tenant-model-v1.md §2.1).
#[derive(Debug, Clone, PartialEq)]
pub struct ProvisionOutcome {
    pub ilk_id: String,
    pub created: bool,
    pub registration_status: String,
    pub tenant_id: Option<String>,
}

/// ILK_PROVISION of `input` to `config.target`.
pub async fn provision_ilk(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    input: &ProvisionInput,
) -> Result<ProvisionOutcome, IdentityError> {
    let sender = dispatcher.sender_snapshot();
    let request = provision_request(&sender.full_name(), &config.target, input)?;
    let matcher = system_request_matcher(MSG_ILK_PROVISION_RESPONSE);
    let labels = RpcRequestLabels::new(
        &config.target,
        MSG_ILK_PROVISION,
        MSG_ILK_PROVISION_RESPONSE,
    );
    let msg = dispatcher
        .send_with_matcher(request, matcher, labels, config.timeout)
        .await
        .map_err(map_rpc_err)?;
    tracing::debug!(
        target = %config.target,
        channel = %input.channel_type,
        response_msg = %msg.meta.msg.as_deref().unwrap_or(""),
        "identity provision response matched"
    );
    parse_provision_response(msg)
}

/// The `ILK_PROVISION` of `input`, from `sender` to `target`: `{ich_id, channel_type, address,
/// scope, tenant_id, ilk_type}`, the channel's type and address trimmed and lowercased as
/// identity keys them, its ICH id the stable one of that channel in `scope`.
fn provision_request(
    sender: &str,
    target: &str,
    input: &ProvisionInput,
) -> Result<WireMessage, IdentityError> {
    let channel_type = normalize(&input.channel_type);
    let address = normalize(&input.address);
    let scope = input.scope.trim();
    let ich_id = stable_ich_id(&channel_type, &address, scope)
        .map_err(|err| IdentityError::Other(format!("invalid provision ICH seed: {err}")))?;
    Ok(WireMessage {
        routing: Routing {
            src: String::new(),
            src_l2_name: Some(sender.to_string()),
            dst: Destination::Unicast(target.to_string()),
            ttl: 16,
            trace_id: String::new(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(MSG_ILK_PROVISION.to_string()),
            ..Meta::default()
        },
        payload: {
            let mut payload = serde_json::json!({
                "ich_id": ich_id,
                "channel_type": channel_type,
                "address": address,
                "scope": scope,
                "tenant_id": input.tenant_id.trim(),
                "ilk_type": input.ilk_type.trim(),
            });
            if let Some(phone) = input
                .phone
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                payload["phone"] = serde_json::Value::String(phone.to_string());
            }
            payload
        },
    })
}

/// The node's own channel as identity holds it, after `ensure_own_ich`.
#[derive(Debug, Clone)]
pub struct EnsureOwnIchResult {
    pub ilk_id: String,
    pub ich_id: String,
    pub owner_l2_name: Option<String>,
    pub enabled: bool,
}

/// A channel added to an ILK with `ILK_ADD_CHANNEL`: the ILK, and the channel's stable id, type
/// and address as identity keys them (trimmed; the type and the address lowercased).
#[derive(Debug, Clone, PartialEq)]
struct ChannelToAdd {
    ilk_id: String,
    ich_id: String,
    channel_type: String,
    address: String,
}

impl ChannelToAdd {
    /// The `ILK_ADD_CHANNEL` that adds it, from `sender` to `target`:
    /// `{ilk_id, channel: {ich_id, type, address}}`.
    fn request(&self, sender: &str, target: &str) -> WireMessage {
        WireMessage {
            routing: Routing {
                src: String::new(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast(target.to_string()),
                ttl: 16,
                trace_id: String::new(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_ILK_ADD_CHANNEL.to_string()),
                ..Meta::default()
            },
            payload: serde_json::json!({
                "ilk_id": self.ilk_id,
                "channel": {
                    "ich_id": self.ich_id,
                    "type": self.channel_type,
                    "address": self.address,
                }
            }),
        }
    }
}

/// The node's own channel on its own ILK, its ICH id the stable one of `(channel_type, address)`
/// in `tenant_id`'s scope.
fn own_ich_channel(
    own_ilk_id: &str,
    tenant_id: &str,
    channel_type: &str,
    address: &str,
) -> Result<ChannelToAdd, IdentityError> {
    let channel_type = normalize(channel_type);
    let address = normalize(address);
    let own_ilk_id = own_ilk_id.trim();
    let tenant_id = tenant_id.trim();
    if own_ilk_id.is_empty()
        || tenant_id.is_empty()
        || channel_type.is_empty()
        || address.is_empty()
    {
        return Err(IdentityError::Other(
            "own_ilk_id, tenant_id, channel_type and address must be non-empty".to_string(),
        ));
    }
    let ich_id = stable_ich_id(&channel_type, &address, tenant_id)
        .map_err(|err| IdentityError::Other(format!("invalid own ICH seed: {err}")))?;
    Ok(ChannelToAdd {
        ilk_id: own_ilk_id.to_string(),
        ich_id,
        channel_type,
        address,
    })
}

/// The node's own channel on its own ILK (`own_ich_channel`), added with `ILK_ADD_CHANNEL` to
/// `config.target`: it requires `status` `ok`, with the ILK, the channel's owner and whether it is
/// enabled; a channel identity holds disabled is enabled with `ICH_SET_ENABLED`. A refusal reads as
/// `IdentityError::Other` with identity's code (`ILK_ADD_CHANNEL rejected: <code>`).
pub async fn ensure_own_ich(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    own_ilk_id: &str,
    tenant_id: &str,
    channel_type: &str,
    address: &str,
) -> Result<EnsureOwnIchResult, IdentityError> {
    let channel = own_ich_channel(own_ilk_id, tenant_id, channel_type, address)?;
    let sender = dispatcher.sender_snapshot();
    let request = channel.request(&sender.full_name(), &config.target);
    let matcher = system_request_matcher(MSG_ILK_ADD_CHANNEL_RESPONSE);
    let labels = RpcRequestLabels::new(
        &config.target,
        MSG_ILK_ADD_CHANNEL,
        MSG_ILK_ADD_CHANNEL_RESPONSE,
    );
    let msg = dispatcher
        .send_with_matcher(request, matcher, labels, config.timeout)
        .await
        .map_err(map_rpc_err)?;
    if msg.meta.msg.as_deref() != Some(MSG_ILK_ADD_CHANNEL_RESPONSE) {
        if msg.meta.msg.as_deref() == Some(MSG_UNREACHABLE)
            || msg.meta.msg.as_deref() == Some(MSG_TTL_EXCEEDED)
        {
            return Err(IdentityError::Unavailable);
        }
        return Err(IdentityError::Other(
            "invalid ILK_ADD_CHANNEL response".to_string(),
        ));
    }
    let status = msg
        .payload
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !status.eq_ignore_ascii_case("ok") {
        let code = msg
            .payload
            .get("error_code")
            .and_then(|v| v.as_str())
            .unwrap_or("error");
        return Err(IdentityError::Other(format!(
            "ILK_ADD_CHANNEL rejected: {code}"
        )));
    }
    let ilk_id = msg
        .payload
        .get("ilk_id")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| IdentityError::Other("ILK_ADD_CHANNEL response missing ilk_id".to_string()))?
        .to_string();
    let owner_l2_name = msg
        .payload
        .get("owner_l2_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.to_string());
    let mut enabled = msg
        .payload
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !enabled {
        enabled = set_ich_enabled(dispatcher, config, &channel.ich_id).await?;
    }
    Ok(EnsureOwnIchResult {
        ilk_id,
        ich_id: channel.ich_id,
        owner_l2_name,
        enabled,
    })
}

/// `ICH_SET_ENABLED` of `ich_id` to `config.target`: whether identity holds it enabled now.
async fn set_ich_enabled(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    ich_id: &str,
) -> Result<bool, IdentityError> {
    let sender = dispatcher.sender_snapshot();
    let req = WireMessage {
        routing: Routing {
            src: String::new(),
            src_l2_name: Some(sender.full_name().to_string()),
            dst: Destination::Unicast(config.target.clone()),
            ttl: 16,
            trace_id: String::new(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(MSG_ICH_SET_ENABLED.to_string()),
            ..Meta::default()
        },
        payload: serde_json::json!({
            "ich_id": ich_id,
            "enabled": true,
        }),
    };
    let matcher = system_request_matcher(MSG_ICH_SET_ENABLED_RESPONSE);
    let labels = RpcRequestLabels::new(
        &config.target,
        MSG_ICH_SET_ENABLED,
        MSG_ICH_SET_ENABLED_RESPONSE,
    );
    let msg = dispatcher
        .send_with_matcher(req, matcher, labels, config.timeout)
        .await
        .map_err(map_rpc_err)?;
    if msg.meta.msg.as_deref() != Some(MSG_ICH_SET_ENABLED_RESPONSE) {
        if msg.meta.msg.as_deref() == Some(MSG_UNREACHABLE)
            || msg.meta.msg.as_deref() == Some(MSG_TTL_EXCEEDED)
        {
            return Err(IdentityError::Unavailable);
        }
        return Err(IdentityError::Other(
            "invalid ICH_SET_ENABLED response".to_string(),
        ));
    }
    let status = msg
        .payload
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !status.eq_ignore_ascii_case("ok") {
        let code = msg
            .payload
            .get("error_code")
            .and_then(|v| v.as_str())
            .unwrap_or("error");
        return Err(IdentityError::Other(format!(
            "ICH_SET_ENABLED rejected: {code}"
        )));
    }
    Ok(msg
        .payload
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true))
}

fn system_request_matcher(response_msg: &str) -> PendingMatcher {
    PendingMatcher::new(
        vec![RouteMatch::exact(SYSTEM_KIND, response_msg)],
        vec![
            RouteMatch::exact(SYSTEM_KIND, MSG_UNREACHABLE),
            RouteMatch::exact(SYSTEM_KIND, MSG_TTL_EXCEEDED),
        ],
        vec![RouteMatch::any_msg_type(SYSTEM_KIND)],
    )
}

fn map_rpc_err(err: RpcError) -> IdentityError {
    match err {
        RpcError::Timeout { .. } => IdentityError::Timeout,
        RpcError::Disconnected | RpcError::Node(_) => IdentityError::Unavailable,
        other => IdentityError::Other(other.to_string()),
    }
}

fn parse_provision_response(msg: WireMessage) -> Result<ProvisionOutcome, IdentityError> {
    if msg.meta.msg.as_deref() == Some(MSG_ILK_PROVISION_RESPONSE) {
        let status = msg
            .payload
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if status.eq_ignore_ascii_case("ok") {
            if let Some(ilk_id) = msg.payload.get("ilk_id").and_then(|v| v.as_str()) {
                if !ilk_id.trim().is_empty() {
                    let text = |field: &str| {
                        msg.payload
                            .get(field)
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    };
                    return Ok(ProvisionOutcome {
                        ilk_id: ilk_id.to_string(),
                        // An older SY.identity says nothing: treat it as created, today's reading.
                        created: msg
                            .payload
                            .get("created")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true),
                        registration_status: text("registration_status")
                            .unwrap_or_else(|| "temporary".to_string()),
                        tenant_id: text("tenant_id"),
                    });
                }
            }
            return Err(IdentityError::Other(
                "provision response missing ilk_id".to_string(),
            ));
        }
        let code = msg
            .payload
            .get("error_code")
            .and_then(|v| v.as_str())
            .unwrap_or("error");
        // Identity's reason goes after the code, so SY.cloud can tell Cloud which (FINDINGS A-495).
        return Err(IdentityError::Other(
            match msg.payload.get("message").and_then(|v| v.as_str()) {
                Some(message) if !message.trim().is_empty() => {
                    format!("provision rejected: {code}: {}", message.trim())
                }
                _ => format!("provision rejected: {code}"),
            },
        ));
    }
    if msg.meta.msg.as_deref() == Some(MSG_UNREACHABLE)
        || msg.meta.msg.as_deref() == Some(MSG_TTL_EXCEEDED)
    {
        return Err(IdentityError::Unavailable);
    }
    Err(IdentityError::Other(
        "invalid provision response".to_string(),
    ))
}

fn normalize(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
    use serde_json::json;

    const TENANT: &str = "tnt:9c4e2a10-0000-4b1c-8d2e-0000000000aa";
    const SY_CLOUD: &str = "SY.cloud@motherbee";
    const IDENTITY: &str = "SY.identity@motherbee";

    /// SY.cloud's door channel: on its own ILK, with the channel id of `(cloud, door)` in the root
    /// tenant's scope, the one `publish_cloud_endpoint` externalizes.
    #[test]
    fn the_own_channel_goes_to_the_own_ilk_with_the_scopes_channel_id() {
        let own_ilk = fluxbee_sdk::deterministic_system_ilk_id(SY_CLOUD);
        let channel = own_ich_channel(
            &format!(" {own_ilk} "),
            DEFAULT_ROOT_TENANT_ID,
            "Cloud",
            " Door ",
        )
        .expect("a channel");
        let door = stable_ich_id("cloud", "door", DEFAULT_ROOT_TENANT_ID).unwrap();
        assert_eq!(
            channel,
            ChannelToAdd {
                ilk_id: own_ilk.clone(),
                ich_id: door.clone(),
                channel_type: "cloud".to_string(),
                address: "door".to_string(),
            }
        );
        let request = channel.request(SY_CLOUD, IDENTITY);
        assert!(matches!(
            request.routing.dst,
            Destination::Unicast(ref dst) if dst == IDENTITY
        ));
        assert_eq!(request.routing.src_l2_name.as_deref(), Some(SY_CLOUD));
        assert_eq!(request.meta.msg_type, SYSTEM_KIND);
        assert_eq!(request.meta.msg.as_deref(), Some(MSG_ILK_ADD_CHANNEL));
        assert_eq!(
            request.payload,
            json!({
                "ilk_id": own_ilk,
                "channel": {"ich_id": door, "type": "cloud", "address": "door"}
            })
        );
        let err = own_ich_channel("ilk:x", " ", "cloud", "door").unwrap_err();
        assert!(err.to_string().contains("must be non-empty"), "{err}");
    }

    /// A person's ILK_PROVISION names their channel in the scope given, with that scope's channel
    /// id, the tenant they are charged to and their type.
    #[test]
    fn a_provision_names_the_channel_in_its_scope_and_the_tenant() {
        let input = ProvisionInput {
            channel_type: "cloud".to_string(),
            address: " Juan@Acme.com ".to_string(),
            scope: DEFAULT_ROOT_TENANT_ID.to_string(),
            tenant_id: TENANT.to_string(),
            ilk_type: "human".to_string(),
            phone: None,
        };
        let request = provision_request(SY_CLOUD, IDENTITY, &input).expect("a request");
        assert_eq!(request.routing.src_l2_name.as_deref(), Some(SY_CLOUD));
        assert_eq!(request.meta.msg.as_deref(), Some(MSG_ILK_PROVISION));
        assert_eq!(
            request.payload,
            json!({
                "ich_id": stable_ich_id("cloud", "juan@acme.com", DEFAULT_ROOT_TENANT_ID).unwrap(),
                "channel_type": "cloud",
                "address": "juan@acme.com",
                "scope": DEFAULT_ROOT_TENANT_ID,
                "tenant_id": TENANT,
                "ilk_type": "human",
            })
        ); // A registration's phone goes along, for identity to check (FINDINGS A-495).
        let with_phone = ProvisionInput {
            phone: Some(" +54 11 5555 0100 ".to_string()),
            ..input
        };
        let request = provision_request(SY_CLOUD, IDENTITY, &with_phone).expect("a request");
        assert_eq!(request.payload["phone"], "+54 11 5555 0100");
    }
}
