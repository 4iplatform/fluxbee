//! SY.cloud's requests to SY.identity (docs/ich-and-identifiers-v1.md §11.1): the temporary person
//! a `register_human` provisions, named by an identifier (`provision_ilk`, `ILK_PROVISION`), and
//! its own door channel on its own system ILK (`ensure_own_ich`, `ILK_ADD_CHANNEL` then
//! `ICH_SET_ENABLED`). A channel holds no address, and a person no channel: the two requests share
//! nothing.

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

/// A person to provision: the identifier that names them outside (its type, the medium's word, and
/// the identifier itself), the scope it names them in (`fluxbee_sdk::INSTALLATION_SCOPE` for a
/// Fluxbee Cloud signup's email, else the tenant's id), the tenant they are charged to, and their
/// ILK type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionInput {
    pub id_type: String,
    pub identifier: String,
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
        id_type = %input.id_type,
        response_msg = %msg.meta.msg.as_deref().unwrap_or(""),
        "identity provision response matched"
    );
    parse_provision_response(msg)
}

/// The `ILK_PROVISION` of `input`, from `sender` to `target`: `{type, identifier, scope,
/// tenant_id, ilk_type}`, with `phone` when the input has one. The type goes trimmed and in lower
/// case; the identifier trimmed, its letters' case kept: SY.identity takes it by its type's rule
/// (`fluxbee_sdk::canonical_identifier`) and ignores the case when it looks it up. One with no
/// type or no identifier names nobody, and is refused here.
fn provision_request(
    sender: &str,
    target: &str,
    input: &ProvisionInput,
) -> Result<WireMessage, IdentityError> {
    let id_type = normalize(&input.id_type);
    let identifier = input.identifier.trim();
    if id_type.is_empty() || identifier.is_empty() {
        return Err(IdentityError::Other(
            "a provision's type and identifier must be non-empty".to_string(),
        ));
    }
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
                "type": id_type,
                "identifier": identifier,
                "scope": input.scope.trim(),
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

/// The node's own channel as identity holds it, after `ensure_own_ich`: the ILK that speaks
/// through it, its id, the node that operates it (the one that asked, by its full name) and
/// whether it is enabled.
#[derive(Debug, Clone)]
pub struct EnsureOwnIchResult {
    pub ilk_id: String,
    pub ich_id: String,
    pub node: Option<String>,
    pub enabled: bool,
}

/// A channel written on an ILK with `ILK_ADD_CHANNEL`: the ILK that speaks through it, the
/// channel's stable id and its type (trimmed, in lower case). It holds no address: what names the
/// channel outside is only the seed of its id.
#[derive(Debug, Clone, PartialEq)]
struct ChannelToAdd {
    ilk_id: String,
    ich_id: String,
    channel_type: String,
}

impl ChannelToAdd {
    /// The `ILK_ADD_CHANNEL` that writes it, from `sender` to `target`:
    /// `{ilk_id, ich_id, channel_type}`. No `identifier`: that one is an ED's own, and a node that
    /// writes the channel on its own ILK has none.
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
                "ich_id": self.ich_id,
                "channel_type": self.channel_type,
            }),
        }
    }
}

/// The node's own channel on its own ILK, its ICH id the stable one of its type and of what names
/// it outside (`fluxbee_sdk::stable_ich_id(channel_type, outside_name)`): the same for whoever
/// computes it, in no tenant's scope.
fn own_ich_channel(
    own_ilk_id: &str,
    channel_type: &str,
    outside_name: &str,
) -> Result<ChannelToAdd, IdentityError> {
    let channel_type = normalize(channel_type);
    let own_ilk_id = own_ilk_id.trim();
    if own_ilk_id.is_empty() || channel_type.is_empty() || outside_name.trim().is_empty() {
        return Err(IdentityError::Other(
            "own_ilk_id, channel_type and outside_name must be non-empty".to_string(),
        ));
    }
    let ich_id = stable_ich_id(&channel_type, outside_name)
        .map_err(|err| IdentityError::Other(format!("invalid own ICH seed: {err}")))?;
    Ok(ChannelToAdd {
        ilk_id: own_ilk_id.to_string(),
        ich_id,
        channel_type,
    })
}

/// The node's own channel on its own ILK (`own_ich_channel`), written with `ILK_ADD_CHANNEL` to
/// `config.target`: it requires `status` `ok`, with the ILK, the node identity holds as the
/// channel's (the one that asked) and whether it is enabled; a channel identity holds disabled, as
/// a new one is born, is enabled with `ICH_SET_ENABLED`. A refusal reads as `IdentityError::Other`
/// with identity's code (`ILK_ADD_CHANNEL rejected: <code>`).
pub async fn ensure_own_ich(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    own_ilk_id: &str,
    channel_type: &str,
    outside_name: &str,
) -> Result<EnsureOwnIchResult, IdentityError> {
    let channel = own_ich_channel(own_ilk_id, channel_type, outside_name)?;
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
    let node = msg
        .payload
        .get("node")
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
        node,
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

/// ILK_PROVISION's answer, `{status, ilk_id, registration_status, tenant_id, created}`: an `ok`
/// one names the ILK, whether it was created now and its registration status, or it is no answer
/// to use (SY.cloud decides between an account that exists and a signup to hand on by the last
/// two). A refusal keeps identity's code, and its reason after it.
fn parse_provision_response(msg: WireMessage) -> Result<ProvisionOutcome, IdentityError> {
    if msg.meta.msg.as_deref() == Some(MSG_ILK_PROVISION_RESPONSE) {
        let status = msg
            .payload
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if status.eq_ignore_ascii_case("ok") {
            let text = |field: &str| {
                msg.payload
                    .get(field)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
            };
            let missing =
                |field: &str| IdentityError::Other(format!("provision response missing {field}"));
            return Ok(ProvisionOutcome {
                ilk_id: text("ilk_id").ok_or_else(|| missing("ilk_id"))?,
                created: msg
                    .payload
                    .get("created")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| missing("created"))?,
                registration_status: text("registration_status")
                    .ok_or_else(|| missing("registration_status"))?,
                tenant_id: text("tenant_id"),
            });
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
    use fluxbee_sdk::INSTALLATION_SCOPE;
    use serde_json::json;

    const TENANT: &str = "tnt:9c4e2a10-0000-4b1c-8d2e-0000000000aa";
    const SY_CLOUD: &str = "SY.cloud@motherbee";
    const IDENTITY: &str = "SY.identity@motherbee";

    /// SY.cloud's door channel: on its own ILK, with the channel id of `(cloud, door)`, the one
    /// `publish_cloud_endpoint` externalizes, and no address.
    #[test]
    fn the_own_channel_goes_to_the_own_ilk_with_its_stable_channel_id() {
        let own_ilk = fluxbee_sdk::deterministic_system_ilk_id(SY_CLOUD);
        let channel =
            own_ich_channel(&format!(" {own_ilk} "), "Cloud", " Door ").expect("a channel");
        let door = stable_ich_id("cloud", "door").unwrap();
        assert_eq!(
            channel,
            ChannelToAdd {
                ilk_id: own_ilk.clone(),
                ich_id: door.clone(),
                channel_type: "cloud".to_string(),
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
            json!({"ilk_id": own_ilk, "ich_id": door, "channel_type": "cloud"})
        );
        for (ilk, channel_type, outside_name) in [
            (" ", "cloud", "door"),
            ("ilk:x", " ", "door"),
            ("ilk:x", "cloud", " "),
        ] {
            let err = own_ich_channel(ilk, channel_type, outside_name).unwrap_err();
            assert!(err.to_string().contains("must be non-empty"), "{err}");
        }
    }

    /// A person's ILK_PROVISION names their identifier in the scope given, the tenant they are
    /// charged to and their type: no channel, no channel id, no address.
    #[test]
    fn a_provision_names_the_identifier_in_its_scope_and_the_tenant() {
        let input = ProvisionInput {
            id_type: " Email ".to_string(),
            identifier: " Juan@Acme.com ".to_string(),
            scope: INSTALLATION_SCOPE.to_string(),
            tenant_id: TENANT.to_string(),
            ilk_type: "human".to_string(),
            phone: None,
        };
        let request = provision_request(SY_CLOUD, IDENTITY, &input).expect("a request");
        assert_eq!(request.routing.src_l2_name.as_deref(), Some(SY_CLOUD));
        assert_eq!(request.meta.msg.as_deref(), Some(MSG_ILK_PROVISION));
        // The identifier keeps its letters' case: identity takes it by its type's rule.
        assert_eq!(
            request.payload,
            json!({
                "type": "email",
                "identifier": "Juan@Acme.com",
                "scope": INSTALLATION_SCOPE,
                "tenant_id": TENANT,
                "ilk_type": "human",
            })
        );
        // A registration's phone goes along, for identity to check (FINDINGS A-495).
        let with_phone = ProvisionInput {
            phone: Some(" +54 11 5555 0100 ".to_string()),
            ..input.clone()
        };
        let request = provision_request(SY_CLOUD, IDENTITY, &with_phone).expect("a request");
        assert_eq!(request.payload["phone"], "+54 11 5555 0100");
        // One that names nobody is refused before it is sent.
        for (id_type, identifier) in [(" ", "juan@acme.com"), ("email", " ")] {
            let nobody = ProvisionInput {
                id_type: id_type.to_string(),
                identifier: identifier.to_string(),
                ..input.clone()
            };
            let err = provision_request(SY_CLOUD, IDENTITY, &nobody).unwrap_err();
            assert!(err.to_string().contains("must be non-empty"), "{err}");
        }
    }

    /// ILK_PROVISION's answer names the ILK, whether it was created now and its status: SY.cloud
    /// tells an account that exists from a signup to hand on by them, so one that leaves any out
    /// is no answer to use; a refusal keeps identity's code and its reason.
    #[test]
    fn a_provision_answer_names_the_ilk_whether_it_was_created_and_its_status() {
        let answer = |payload: serde_json::Value| {
            parse_provision_response(WireMessage {
                routing: Routing {
                    src: String::new(),
                    src_l2_name: Some(IDENTITY.to_string()),
                    dst: Destination::Unicast(SY_CLOUD.to_string()),
                    ttl: 16,
                    trace_id: String::new(),
                },
                meta: Meta {
                    msg_type: SYSTEM_KIND.to_string(),
                    msg: Some(MSG_ILK_PROVISION_RESPONSE.to_string()),
                    ..Meta::default()
                },
                payload,
            })
        };
        let found = json!({
            "status": "ok", "ilk_id": "ilk:x", "registration_status": "complete",
            "tenant_id": TENANT, "created": false,
        });
        assert_eq!(
            answer(found.clone()).expect("an outcome"),
            ProvisionOutcome {
                ilk_id: "ilk:x".to_string(),
                created: false,
                registration_status: "complete".to_string(),
                tenant_id: Some(TENANT.to_string()),
            }
        );
        for field in ["ilk_id", "created", "registration_status"] {
            let mut without = found.clone();
            without.as_object_mut().unwrap().remove(field);
            let err = answer(without).unwrap_err();
            assert!(err.to_string().contains(field), "{field}: {err}");
        }
        let err = answer(json!({
            "status": "error", "error_code": "ADDRESS_TAKEN",
            "message": " another ILK holds the identifier in the installation's scope ",
        }))
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "other: provision rejected: ADDRESS_TAKEN: another ILK holds the identifier in the \
             installation's scope"
        );
        // A refusal with no reason keeps its code alone.
        let err = answer(json!({"status": "error", "error_code": "TENANT_DELETED"})).unwrap_err();
        assert_eq!(err.to_string(), "other: provision rejected: TENANT_DELETED");
    }
}
