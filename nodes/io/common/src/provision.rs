#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fluxbee_sdk::protocol::{
    Destination, Message as WireMessage, Meta, Routing, MSG_TTL_EXCEEDED, MSG_UNREACHABLE,
    SYSTEM_KIND,
};
use fluxbee_sdk::{
    stable_ich_id, PendingMatcher, RouteMatch, RouterDispatcher, RpcError, RpcRequestLabels,
    DEFAULT_ROOT_TENANT_ID, MSG_ICH_SET_ENABLED, MSG_ICH_SET_ENABLED_RESPONSE, MSG_ILK_ADD_CHANNEL,
    MSG_ILK_PROVISION, MSG_ILK_PROVISION_RESPONSE,
};

use crate::identity::{IdentityError, IdentityProvisioner, ResolveOrCreateInput};

const MSG_ILK_ADD_CHANNEL_RESPONSE: &str = "ILK_ADD_CHANNEL_RESPONSE";

#[derive(Debug, Clone)]
pub struct IdentityProvisionConfig {
    pub target: String,
    pub timeout: Duration,
}

impl Default for IdentityProvisionConfig {
    fn default() -> Self {
        Self {
            target: "SY.identity@motherbee".to_string(),
            timeout: Duration::from_secs(10),
        }
    }
}

/// Identity provisioner backed by the canonical `RouterDispatcher`. Replaces
/// the previous `RouterInbox`-based plumbing.
pub struct FluxbeeIdentityProvisioner {
    dispatcher: Arc<RouterDispatcher>,
    config: IdentityProvisionConfig,
}

impl FluxbeeIdentityProvisioner {
    pub fn new(dispatcher: Arc<RouterDispatcher>, config: IdentityProvisionConfig) -> Self {
        Self { dispatcher, config }
    }

    async fn call_provision_target(
        &self,
        target: &str,
        input: &ResolveOrCreateInput,
    ) -> Result<String, IdentityError> {
        strict_provision_ilk(&self.dispatcher, &self.config, target, input).await
    }
}

pub async fn strict_provision_ilk(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    target: &str,
    input: &ResolveOrCreateInput,
) -> Result<String, IdentityError> {
    provision_ilk_in_scope(dispatcher, config, target, input, None)
        .await
        .map(|outcome| outcome.ilk_id)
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

/// ILK_PROVISION with an explicit channel `scope`: the namespace the address lives in, and the
/// seed of its ICH id. `None` is the input's tenant, which is what every IO node uses; only
/// IO.cloud names another one, the installation-wide scope of a Fluxbee Cloud account's email.
pub async fn provision_ilk_in_scope(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    target: &str,
    input: &ResolveOrCreateInput,
    scope: Option<&str>,
) -> Result<ProvisionOutcome, IdentityError> {
    let normalized_channel = normalize_identity_field(&input.channel, true);
    let normalized_address = normalize_identity_field(&input.external_id, true);
    let scope = scope.map(str::trim).filter(|value| !value.is_empty());
    let ich_id = stable_ich_id(
        &normalized_channel,
        &normalized_address,
        scope.unwrap_or_else(|| input.tenant_id.as_deref().unwrap_or("")),
    )
    .map_err(|err| IdentityError::Other(format!("invalid provision ICH seed: {err}")))?;
    let mut payload = serde_json::json!({
        "ich_id": ich_id,
        "channel_type": normalized_channel,
        "address": normalized_address,
    });
    if let Some(scope) = scope {
        payload["scope"] = serde_json::json!(scope);
    }
    if let Some(tenant_id) = input
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        payload["tenant_id"] = serde_json::json!(tenant_id);
    }
    if let Some(ilk_type) = input
        .ilk_type
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        payload["ilk_type"] = serde_json::json!(ilk_type);
    }
    let sender = dispatcher.sender_snapshot();
    let req = WireMessage {
        routing: Routing {
            src: String::new(),
            src_l2_name: Some(sender.full_name().to_string()),
            dst: Destination::Unicast(target.to_string()),
            ttl: 16,
            trace_id: String::new(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(MSG_ILK_PROVISION.to_string()),
            ..Meta::default()
        },
        payload,
    };
    let matcher = system_request_matcher(MSG_ILK_PROVISION_RESPONSE);
    let labels = RpcRequestLabels::new(target, MSG_ILK_PROVISION, MSG_ILK_PROVISION_RESPONSE);
    let msg = dispatcher
        .send_with_matcher(req, matcher, labels, config.timeout)
        .await
        .map_err(map_rpc_err)?;
    tracing::debug!(
        target = %target,
        channel = %normalized_channel,
        address = %normalized_address,
        response_msg = %msg.meta.msg.as_deref().unwrap_or(""),
        "identity provision response matched"
    );
    parse_provision_response(msg)
}

#[derive(Debug, Clone)]
pub struct EnsureOwnIchResult {
    pub ilk_id: String,
    pub ich_id: String,
    pub owner_l2_name: Option<String>,
    pub enabled: bool,
}

/// A channel an IO adds to an ILK with `ILK_ADD_CHANNEL`: the ILK, and the channel's stable id,
/// type and address as identity keys them (trimmed; the type and the address lowercased).
#[derive(Debug, Clone, PartialEq)]
struct ChannelToAdd {
    ilk_id: String,
    ich_id: String,
    channel_type: String,
    address: String,
}

impl ChannelToAdd {
    /// The `ILK_ADD_CHANNEL` that adds it, from `sender` (the IO's node name) to `target`:
    /// `{ilk_id, channel: {ich_id, type, address}}`. It names no scope: identity places the
    /// channel, in the ILK's tenant or, for an IO that works for its ED, in the installation's.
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

/// The IO's own channel on its own ILK, in its own tenant's scope (`ensure_own_ich`).
fn own_ich_channel(
    self_ilk_id: &str,
    self_tenant_id: &str,
    channel_type: &str,
    address: &str,
) -> Result<ChannelToAdd, IdentityError> {
    let normalized_channel = normalize_identity_field(channel_type, true);
    let normalized_address = normalize_identity_field(address, true);
    let normalized_self_ilk_id = self_ilk_id.trim();
    let normalized_self_tenant_id = self_tenant_id.trim();
    if normalized_self_ilk_id.is_empty()
        || normalized_self_tenant_id.is_empty()
        || normalized_channel.is_empty()
        || normalized_address.is_empty()
    {
        return Err(IdentityError::Other(
            "self_ilk_id, self_tenant_id, channel_type and address must be non-empty".to_string(),
        ));
    }
    let ich_id = stable_ich_id(
        &normalized_channel,
        &normalized_address,
        normalized_self_tenant_id,
    )
    .map_err(|err| IdentityError::Other(format!("invalid own ICH seed: {err}")))?;
    Ok(ChannelToAdd {
        ilk_id: normalized_self_ilk_id.to_string(),
        ich_id,
        channel_type: normalized_channel,
        address: normalized_address,
    })
}

pub async fn ensure_own_ich(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    target: &str,
    self_ilk_id: &str,
    self_tenant_id: &str,
    channel_type: &str,
    address: &str,
) -> Result<EnsureOwnIchResult, IdentityError> {
    let channel = own_ich_channel(self_ilk_id, self_tenant_id, channel_type, address)?;
    add_channel(dispatcher, config, target, channel).await
}

/// The IO's own address added to the person it carries (docs/digital-executive-v1-stage-4.md
/// §1.2, §3.1): an `ILK_ADD_CHANNEL` of `{ilk_id: person_ilk, channel: {ich_id, type, address}}`
/// to `config.target`. The IO calls it once identity confirms its person
/// (`crate::person_assignment`).
///
/// - **Its channel id** is the stable id of `(channel_type, address)` in the installation's scope,
///   the root tenant's id (`DEFAULT_ROOT_TENANT_ID`): the id identity minted for the ED's
///   identifying email at its birth, so the IO's call takes that channel over as its owner rather
///   than adding a second one.
/// - **Its scope** is identity's to choose: an ED's address goes in the installation's scope, and
///   only from an IO that works for the ED as its `channel`.
/// - **It requires** `status` `ok`, with the ILK; a channel identity holds disabled is enabled
///   with `ICH_SET_ENABLED`, as `ensure_own_ich` does. A refusal reads as `IdentityError::Other`
///   with identity's code (`ILK_ADD_CHANNEL rejected: <code>`).
pub async fn register_own_address(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    person_ilk: &str,
    channel_type: &str,
    address: &str,
) -> Result<EnsureOwnIchResult, IdentityError> {
    let channel = own_address_channel(person_ilk, channel_type, address)?;
    add_channel(dispatcher, config, &config.target, channel).await
}

/// The channel `register_own_address` adds: the IO's address on its person, with the channel id
/// of the installation's scope.
fn own_address_channel(
    person_ilk: &str,
    channel_type: &str,
    address: &str,
) -> Result<ChannelToAdd, IdentityError> {
    let channel_type = normalize_identity_field(channel_type, true);
    let address = normalize_identity_field(address, true);
    let person_ilk = person_ilk.trim();
    if person_ilk.is_empty() || channel_type.is_empty() || address.is_empty() {
        return Err(IdentityError::Other(
            "person_ilk, channel_type and address must be non-empty".to_string(),
        ));
    }
    let ich_id = stable_ich_id(&channel_type, &address, DEFAULT_ROOT_TENANT_ID)
        .map_err(|err| IdentityError::Other(format!("invalid own address ICH seed: {err}")))?;
    Ok(ChannelToAdd {
        ilk_id: person_ilk.to_string(),
        ich_id,
        channel_type,
        address,
    })
}

/// Sends `channel`'s `ILK_ADD_CHANNEL` to `target` and reads identity's answer: `status` `ok`
/// with the ILK, the channel's owner, and whether it is enabled; a disabled one is enabled with
/// `ICH_SET_ENABLED`.
async fn add_channel(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    target: &str,
    channel: ChannelToAdd,
) -> Result<EnsureOwnIchResult, IdentityError> {
    let sender = dispatcher.sender_snapshot();
    let req = channel.request(&sender.full_name(), target);
    let matcher = system_request_matcher(MSG_ILK_ADD_CHANNEL_RESPONSE);
    let labels = RpcRequestLabels::new(target, MSG_ILK_ADD_CHANNEL, MSG_ILK_ADD_CHANNEL_RESPONSE);
    let msg = dispatcher
        .send_with_matcher(req, matcher, labels, config.timeout)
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
        enabled = set_ich_enabled(dispatcher, config, target, &channel.ich_id, true).await?;
    }
    Ok(EnsureOwnIchResult {
        ilk_id,
        ich_id: channel.ich_id,
        owner_l2_name,
        enabled,
    })
}

pub async fn set_ich_enabled(
    dispatcher: &Arc<RouterDispatcher>,
    config: &IdentityProvisionConfig,
    target: &str,
    ich_id: &str,
    enabled: bool,
) -> Result<bool, IdentityError> {
    let sender = dispatcher.sender_snapshot();
    let req = WireMessage {
        routing: Routing {
            src: String::new(),
            src_l2_name: Some(sender.full_name().to_string()),
            dst: Destination::Unicast(target.to_string()),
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
            "enabled": enabled,
        }),
    };
    let matcher = system_request_matcher(MSG_ICH_SET_ENABLED_RESPONSE);
    let labels = RpcRequestLabels::new(target, MSG_ICH_SET_ENABLED, MSG_ICH_SET_ENABLED_RESPONSE);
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
        .unwrap_or(enabled))
}

#[async_trait]
impl IdentityProvisioner for FluxbeeIdentityProvisioner {
    async fn provision(
        &self,
        input: &ResolveOrCreateInput,
    ) -> Result<Option<String>, IdentityError> {
        match self.call_provision_target(&self.config.target, input).await {
            Ok(src_ilk) => Ok(Some(src_ilk)),
            // The error itself used to be dropped here, so the only trace of a failed
            // provisioning was the word "unavailable" — which covers a disconnected router, a
            // missing node, an authorization refusal and a malformed response alike. Every
            // external user then entered the mesh with a null src_ilk and nothing said why.
            Err(error @ (IdentityError::Unavailable | IdentityError::Other(_))) => {
                tracing::warn!(
                    target = %self.config.target,
                    channel = %input.channel,
                    external_id = %input.external_id,
                    error = %error,
                    "identity provision failed; falling back to null src_ilk"
                );
                Ok(None)
            }
            Err(IdentityError::Timeout) | Err(IdentityError::Miss) => {
                tracing::warn!(
                    target = %self.config.target,
                    channel = %input.channel,
                    external_id = %input.external_id,
                    timeout_ms = self.config.timeout.as_millis() as u64,
                    "identity provision timeout/miss; falling back to null src_ilk"
                );
                Ok(None)
            }
        }
    }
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
        return Err(IdentityError::Other(format!("provision rejected: {code}")));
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

fn normalize_identity_field(value: &str, lowercase: bool) -> String {
    let trimmed = value.trim();
    if lowercase {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PERSON: &str = "ilk:9c4e2a10-0000-4b1c-8d2e-0000000000ed";
    const TENANT: &str = "tnt:9c4e2a10-0000-4b1c-8d2e-0000000000aa";
    const IO_NODE: &str = "IO.imap.laura@worker1";
    const IDENTITY: &str = "SY.identity@motherbee";

    /// docs/digital-executive-v1-stage-4.md §1.2, §3.1: the IO's address goes to its person with
    /// the channel id of the installation's scope, the one identity mints for the ED's identifying
    /// email, and the request names no scope: identity places the channel.
    #[test]
    fn an_own_address_goes_to_the_person_with_the_installations_channel_id() {
        let channel =
            own_address_channel(&format!(" {PERSON} "), " Email ", " Laura@Acme.Example ")
                .expect("a channel");
        let installation_id =
            stable_ich_id("email", "laura@acme.example", DEFAULT_ROOT_TENANT_ID).unwrap();
        assert_eq!(
            channel,
            ChannelToAdd {
                ilk_id: PERSON.to_string(),
                ich_id: installation_id.clone(),
                channel_type: "email".to_string(),
                address: "laura@acme.example".to_string(),
            }
        );
        assert_ne!(
            channel.ich_id,
            stable_ich_id("email", "laura@acme.example", TENANT).unwrap(),
            "never the id of a tenant's scope"
        );

        let request = channel.request(IO_NODE, IDENTITY);
        assert!(matches!(
            request.routing.dst,
            Destination::Unicast(ref dst) if dst == IDENTITY
        ));
        assert_eq!(request.routing.src_l2_name.as_deref(), Some(IO_NODE));
        assert_eq!(request.meta.msg_type, SYSTEM_KIND);
        assert_eq!(request.meta.msg.as_deref(), Some(MSG_ILK_ADD_CHANNEL));
        assert_eq!(
            request.payload,
            json!({
                "ilk_id": PERSON,
                "channel": {
                    "ich_id": installation_id,
                    "type": "email",
                    "address": "laura@acme.example"
                }
            })
        );
    }

    #[test]
    fn an_own_address_needs_a_person_a_type_and_an_address() {
        for (person, channel_type, address) in [
            ("", "email", "laura@acme.example"),
            ("  ", "email", "laura@acme.example"),
            (PERSON, " ", "laura@acme.example"),
            (PERSON, "email", ""),
        ] {
            let err = own_address_channel(person, channel_type, address).unwrap_err();
            assert!(
                err.to_string()
                    .contains("person_ilk, channel_type and address must be non-empty"),
                "{err}"
            );
        }
    }

    /// `ensure_own_ich` asks as before: the IO's own ILK, with the channel id of its own tenant's
    /// scope.
    #[test]
    fn an_ios_own_channel_keeps_the_channel_id_of_its_tenant() {
        let channel =
            own_ich_channel(" ilk:io ", &format!(" {TENANT} "), "Slack", " T1:C1 ").expect("ok");
        assert_eq!(
            channel.request(IO_NODE, IDENTITY).payload,
            json!({
                "ilk_id": "ilk:io",
                "channel": {
                    "ich_id": stable_ich_id("slack", "t1:c1", TENANT).unwrap(),
                    "type": "slack",
                    "address": "t1:c1"
                }
            })
        );
        let err = own_ich_channel("ilk:io", " ", "slack", "T1:C1").unwrap_err();
        assert!(err.to_string().contains("must be non-empty"), "{err}");
    }

    #[test]
    fn stable_ich_id_is_deterministic() {
        let a =
            stable_ich_id("sim-new", "user.provision.abc1", "tnt:tenant-a").expect("stable ich id");
        let b =
            stable_ich_id("sim-new", "user.provision.abc1", "tnt:tenant-a").expect("stable ich id");
        assert_eq!(a, b);
    }

    #[test]
    fn stable_ich_id_changes_when_input_changes() {
        let a =
            stable_ich_id("sim-new", "user.provision.abc1", "tnt:tenant-a").expect("stable ich id");
        let b =
            stable_ich_id("sim-new", "user.provision.abc2", "tnt:tenant-a").expect("stable ich id");
        assert_ne!(a, b);
    }

    #[test]
    fn stable_ich_id_changes_when_tenant_changes() {
        let a =
            stable_ich_id("sim-new", "user.provision.abc1", "tnt:tenant-a").expect("stable ich id");
        let b =
            stable_ich_id("sim-new", "user.provision.abc1", "tnt:tenant-b").expect("stable ich id");
        assert_ne!(a, b);
    }
}
