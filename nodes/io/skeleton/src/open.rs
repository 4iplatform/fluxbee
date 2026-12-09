//! Opening a conversation to write first (docs/io/io-skeleton-v1-stage-2.md §4). Writing first is
//! the ED's: its node, the IO's `io.dst_node`, asks the IO with `CONVERSATION_OPEN` naming a
//! person's ILK, or an address nobody may hold yet (docs/digital-executive-v1-writes-first.md §4),
//! and gets the conversation's thread, the person's ILK and the `meta.context.io` an answer carries.
//! Its message then goes as any answer does (row 8). The IO only opens and delivers.

use std::time::Duration;

use fluxbee_sdk::identity::{IdentityIchOption, IdentityIlkOption};
use fluxbee_sdk::protocol::Message;
use fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
use serde_json::{json, Value};

use crate::channel::Channel;
use crate::control::Control;
use crate::inbound::{conversation_context, conversation_ids, CLOUD_CHANNEL, EMAIL_CHANNEL};
use crate::message::ADDRESS_MAX_BYTES;
use crate::runtime::not_running;

pub(crate) const MSG_CONVERSATION_OPEN: &str = "CONVERSATION_OPEN";
pub(crate) const MSG_CONVERSATION_OPEN_RESPONSE: &str = "CONVERSATION_OPEN_RESPONSE";

/// A `CONVERSATION_OPEN` that passed the door, waiting for the channel: the request, answered once
/// the channel opened the conversation or did not; the person's address in the channel; and the
/// person, when the request named one. When it named an address, the send worker finds who holds
/// it, or registers it, before the channel opens.
#[derive(Debug, Clone)]
pub(crate) struct OpenRequest {
    pub msg: Message,
    pub address: String,
    pub person: Option<String>,
}

/// Why a conversation was not opened: the answer's `error.code`, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenRefused {
    pub code: String,
    pub message: String,
}

pub(crate) fn refused(code: &str, message: impl Into<String>) -> OpenRefused {
    OpenRefused {
        code: code.to_string(),
        message: message.into(),
    }
}

/// The answer's payload for a refusal.
pub(crate) fn refused_payload(refused: &OpenRefused) -> Value {
    json!({"ok": false, "error": {"code": refused.code, "message": refused.message}})
}

/// The person's address in the channel, from identity's ICH entries, in SY.identity's order: the
/// order an arrival's writer is found in (`known_writer`), from the person to the address. An ED's
/// address, in the root scope; for mail, a Fluxbee Cloud account's login; then the address in the
/// IO's tenant. Each enabled and held by the person; in each, the primary first, then the lowest
/// `ich_id`, so the same entries always give the same address.
pub(crate) fn person_address(
    options: &[IdentityIchOption],
    channel: &str,
    tenant: &str,
    person: &str,
) -> Option<String> {
    let held = |channel: &str, scope: &str, fits: fn(&IdentityIlkOption) -> bool| {
        options
            .iter()
            .filter(|option| {
                option.enabled
                    && option.channel_type.eq_ignore_ascii_case(channel)
                    && option.scope.eq_ignore_ascii_case(scope)
                    && option
                        .ilks
                        .iter()
                        .any(|ilk| ilk.ilk_id.eq_ignore_ascii_case(person) && fits(ilk))
            })
            .min_by(|a, b| (!a.is_primary, &a.ich_id).cmp(&(!b.is_primary, &b.ich_id)))
            .map(|option| option.address.clone())
    };
    let ed = held(channel, DEFAULT_ROOT_TENANT_ID, |ilk| ilk.is_virtual);
    let login = || {
        if channel == EMAIL_CHANNEL {
            held(CLOUD_CHANNEL, DEFAULT_ROOT_TENANT_ID, |ilk| {
                ilk.ilk_type.trim() == "human"
            })
        } else {
            None
        }
    };
    ed.or_else(login)
        .or_else(|| held(channel, tenant, |_| true))
}

/// What a request's payload names under `key`: a string, trimmed, not empty.
fn named<'a>(payload: &'a Value, key: &str) -> Option<&'a str> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// An address a `CONVERSATION_OPEN` names, as identity keeps one: at most `ADDRESS_MAX_BYTES`, with
/// no space or control character. Whether the channel can write to it is the channel's to say.
fn open_address(address: &str) -> Result<String, OpenRefused> {
    if address.len() > ADDRESS_MAX_BYTES {
        return Err(refused(
            "invalid_request",
            format!("the address is longer than {ADDRESS_MAX_BYTES} bytes"),
        ));
    }
    if address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(refused(
            "invalid_request",
            "the address has a space or a control character",
        ));
    }
    Ok(address.to_string())
}

impl<C: Channel> Control<C> {
    /// The door of a `CONVERSATION_OPEN`: its sender is the IO's `io.dst_node` (stage 2 §5), the
    /// channel runs, and the request names one of two: a person, who has an address in the channel,
    /// read from identity's shared memory (`options`), never asked of SY.identity; or an address,
    /// whose holder the send worker finds or registers (docs/digital-executive-v1-writes-first.md
    /// §4).
    pub fn open_request(
        &self,
        msg: &Message,
        options: impl FnOnce() -> Result<Vec<IdentityIchOption>, String>,
    ) -> Result<OpenRequest, OpenRefused> {
        if let Some(refusal) = self.sender_refusal(msg) {
            return Err(refused(refusal.reason, refusal.detail));
        }
        if let Some(why) = not_running(self) {
            return Err(refused(why.reason, why.detail));
        }
        let person = match (
            named(&msg.payload, "person_ilk"),
            named(&msg.payload, "address"),
        ) {
            (Some(person), None) => person,
            (None, Some(address)) => {
                return Ok(OpenRequest {
                    msg: msg.clone(),
                    address: open_address(address)?,
                    person: None,
                })
            }
            _ => {
                return Err(refused(
                    "invalid_request",
                    "the request names either a person_ilk ('ilk:<uuid>') or an address",
                ))
            }
        };
        if !(person.starts_with("ilk:") && person.len() > 4) {
            return Err(refused(
                "invalid_request",
                "the person_ilk is not 'ilk:<uuid>'",
            ));
        }
        let options = options().map_err(|error| {
            refused(
                "identity_unavailable",
                format!("identity's shared memory was not read: {error}"),
            )
        })?;
        let channel = self.contract.channel();
        let tenant = self.settings.tenant.as_deref().unwrap_or_default();
        let address = person_address(&options, channel, tenant, person).ok_or_else(|| {
            refused(
                "no_address",
                format!("{person} has no enabled address in {channel} this IO can write to"),
            )
        })?;
        Ok(OpenRequest {
            msg: msg.clone(),
            address,
            person: Some(person.to_string()),
        })
    }
}

/// Opens the conversation to `address`, `person`'s, through the running `instance`, whose own address
/// is `own`, within `deadline`: the answer's payload, with the conversation's thread, the person's
/// ILK and the context an answer carries.
pub(crate) async fn open_through<C: Channel>(
    instance: &C,
    own: &str,
    channel: &str,
    address: &str,
    person: &str,
    deadline: Duration,
) -> Value {
    let opening = match tokio::time::timeout(deadline, instance.open(address)).await {
        Err(_) => {
            return refused_payload(&refused(
                "not_opened",
                format!("the channel took longer than {} s", deadline.as_secs()),
            ))
        }
        Ok(Err(reason)) => return refused_payload(&refused("not_opened", reason)),
        Ok(Ok(opening)) => opening,
    };
    match conversation_ids(&opening.conversation, channel, own, address) {
        Ok((kind, id, thread_id)) => json!({
            "ok": true,
            "thread_id": thread_id,
            "person_ilk": person,
            "context": {"io": conversation_context(channel, own, kind, &id, &thread_id, Some(&opening.reply))},
        }),
        Err(error) => refused_payload(&refused(
            "not_opened",
            format!("the conversation has no thread id: {error:#}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ich(ich_id: &str, channel: &str, address: &str, scope: &str, ilk: &str) -> Value {
        json!({
            "ich_id": ich_id, "channel_type": channel, "address": address, "scope": scope,
            "is_primary": false, "owner_l2_name": null, "enabled": true,
            "ilks": [{"ilk_id": ilk, "tenant_id": scope, "display_name": null, "handler_node": null,
                      "registration_status": "complete", "ilk_type": "human"}]
        })
    }

    fn parsed(entries: Vec<Value>) -> Vec<IdentityIchOption> {
        entries
            .into_iter()
            .map(|entry| serde_json::from_value(entry).expect("an ICH option"))
            .collect()
    }

    #[test]
    fn the_persons_address_is_the_primary_one_in_the_channel_and_tenant() {
        let mut primary = ich("ich:b", "email", "ana@acme.example", "tnt:1", "ilk:ana");
        primary["is_primary"] = json!(true);
        let mut disabled = ich("ich:0", "email", "old@acme.example", "tnt:1", "ilk:ana");
        disabled["enabled"] = json!(false);
        let options = parsed(vec![
            ich(
                "ich:a",
                "email",
                "ana.other@acme.example",
                "tnt:1",
                "ilk:ana",
            ),
            primary,
            disabled,
            ich(
                "ich:1",
                "email",
                "ana@elsewhere.example",
                "tnt:2",
                "ilk:ana",
            ),
            ich("ich:2", "whatsapp", "+5491100000000", "tnt:1", "ilk:ana"),
            ich("ich:3", "email", "bob@acme.example", "tnt:1", "ilk:bob"),
        ]);
        let address = |person: &str| person_address(&options, "email", "tnt:1", person);
        assert_eq!(address("ilk:ana").as_deref(), Some("ana@acme.example"));
        assert_eq!(address("ilk:bob").as_deref(), Some("bob@acme.example"));
        assert_eq!(address("ilk:carla"), None);

        let no_primary: Vec<IdentityIchOption> = options
            .iter()
            .filter(|option| option.ich_id != "ich:b")
            .cloned()
            .collect();
        assert_eq!(
            person_address(&no_primary, "email", "tnt:1", "ilk:ana").as_deref(),
            Some("ana.other@acme.example"),
            "the lowest ich_id"
        );
    }

    /// SY.identity's order (docs/digital-executive-v1-writes-first.md §4): an ED's address in the
    /// root scope, then a Fluxbee Cloud login for mail, then the tenant's.
    #[test]
    fn an_eds_address_and_a_cloud_login_come_before_the_tenants() {
        const ROOT: &str = DEFAULT_ROOT_TENANT_ID;
        let mut ed = ich("ich:9", "email", "laura@ed.example", ROOT, "ilk:laura");
        ed["ilks"][0]["virtual"] = json!(true);
        let options = parsed(vec![
            ich("ich:1", "email", "laura@acme.example", "tnt:1", "ilk:laura"),
            ed,
            ich(
                "ich:2",
                "email",
                "juan.home@acme.example",
                "tnt:1",
                "ilk:juan",
            ),
            ich("ich:5", "cloud", "juan@acme.example", ROOT, "ilk:juan"),
            ich("ich:0", "email", "juan@root.example", ROOT, "ilk:juan"),
            ich("ich:6", "cloud", "pedro@acme.example", ROOT, "ilk:pedro"),
        ]);
        let address =
            |channel: &str, person: &str| person_address(&options, channel, "tnt:1", person);
        assert_eq!(
            address("email", "ilk:laura").as_deref(),
            Some("laura@ed.example"),
            "an ED's address"
        );
        assert_eq!(
            address("email", "ilk:juan").as_deref(),
            Some("juan@acme.example"),
            "a Fluxbee Cloud login; a root address that is no ED's is not one"
        );
        assert_eq!(
            address("email", "ilk:pedro").as_deref(),
            Some("pedro@acme.example")
        );
        assert_eq!(address("whatsapp", "ilk:pedro"), None, "a login is mail");
    }
}
