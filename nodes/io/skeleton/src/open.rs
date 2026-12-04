//! Opening a conversation to write first (docs/io/io-skeleton-v1-stage-2.md §4). Writing first is
//! the ED's: its node, the IO's `io.dst_node`, asks the IO with `CONVERSATION_OPEN` naming a
//! person's ILK, and gets the conversation's thread and the `meta.context.io` an answer carries. Its
//! message then goes as any answer does (row 8). The IO only opens and delivers.

use std::time::Duration;

use fluxbee_sdk::identity::IdentityIchOption;
use fluxbee_sdk::protocol::Message;
use serde_json::{json, Value};

use crate::channel::Channel;
use crate::control::Control;
use crate::inbound::{conversation_context, conversation_ids};
use crate::runtime::not_running_reason;

pub(crate) const MSG_CONVERSATION_OPEN: &str = "CONVERSATION_OPEN";
pub(crate) const MSG_CONVERSATION_OPEN_RESPONSE: &str = "CONVERSATION_OPEN_RESPONSE";

/// A `CONVERSATION_OPEN` that passed the door, waiting for the channel: the request, answered once
/// the channel opened the conversation or did not, and the person's address in the channel.
#[derive(Debug, Clone)]
pub(crate) struct OpenRequest {
    pub msg: Message,
    pub address: String,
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

/// The person's address in the channel, from identity's ICH entries: of the channel's type, in the
/// IO's tenant, enabled, with the person's ILK; the primary first, then the lowest `ich_id`, so the
/// same entries always give the same address.
pub(crate) fn person_address(
    options: &[IdentityIchOption],
    channel: &str,
    tenant: &str,
    person: &str,
) -> Option<String> {
    options
        .iter()
        .filter(|option| {
            option.enabled
                && option.channel_type.eq_ignore_ascii_case(channel)
                && option.scope.eq_ignore_ascii_case(tenant)
                && option
                    .ilks
                    .iter()
                    .any(|ilk| ilk.ilk_id.eq_ignore_ascii_case(person))
        })
        .min_by(|a, b| (!a.is_primary, &a.ich_id).cmp(&(!b.is_primary, &b.ich_id)))
        .map(|option| option.address.clone())
}

impl<C: Channel> Control<C> {
    /// The door of a `CONVERSATION_OPEN`: its sender is the IO's `io.dst_node` (stage 2 §5), the
    /// channel runs, the request names a person, and the person has an address in the channel,
    /// read from identity's shared memory (`options`), never asked of SY.identity.
    pub fn open_request(
        &self,
        msg: &Message,
        options: impl FnOnce() -> Result<Vec<IdentityIchOption>, String>,
    ) -> Result<OpenRequest, OpenRefused> {
        if let Some(refusal) = self.sender_refusal(msg) {
            return Err(refused(refusal.reason, refusal.detail));
        }
        if let Some((reason, detail)) = not_running_reason(self) {
            return Err(refused(&reason, detail));
        }
        let person = msg
            .payload
            .get("person_ilk")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|ilk| ilk.starts_with("ilk:") && ilk.len() > 4)
            .ok_or_else(|| {
                refused(
                    "invalid_request",
                    "the request names no person_ilk ('ilk:<uuid>')",
                )
            })?;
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
                format!("{person} has no enabled address in {channel} in this IO's tenant"),
            )
        })?;
        Ok(OpenRequest {
            msg: msg.clone(),
            address,
        })
    }
}

/// Opens the conversation through the running `instance`, whose own address is `own`, within
/// `deadline`: the answer's payload, with the conversation's thread and the context an answer
/// carries.
pub(crate) async fn open_through<C: Channel>(
    instance: &C,
    own: &str,
    channel: &str,
    request: &OpenRequest,
    deadline: Duration,
) -> Value {
    let opening = match tokio::time::timeout(deadline, instance.open(&request.address)).await {
        Err(_) => {
            return refused_payload(&refused(
                "not_opened",
                format!("the channel took longer than {} s", deadline.as_secs()),
            ))
        }
        Ok(Err(reason)) => return refused_payload(&refused("not_opened", reason)),
        Ok(Ok(opening)) => opening,
    };
    match conversation_ids(&opening.conversation, channel, own, &request.address) {
        Ok((kind, id, thread_id)) => json!({
            "ok": true,
            "thread_id": thread_id,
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

    #[test]
    fn the_persons_address_is_the_primary_one_in_the_channel_and_tenant() {
        let mut primary = ich("ich:b", "email", "ana@acme.example", "tnt:1", "ilk:ana");
        primary["is_primary"] = json!(true);
        let mut disabled = ich("ich:0", "email", "old@acme.example", "tnt:1", "ilk:ana");
        disabled["enabled"] = json!(false);
        let entries = vec![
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
        ];
        let options: Vec<IdentityIchOption> = entries
            .into_iter()
            .map(|entry| serde_json::from_value(entry).expect("an ICH option"))
            .collect();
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
}
