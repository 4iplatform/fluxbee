//! Opening a conversation to write first (docs/io/io-skeleton-v1-stage-2.md §4). Writing first is
//! the ED's: its node, the IO's `io.dst_node`, asks the IO with `CONVERSATION_OPEN` naming a
//! person's ILK, or an address as text (docs/digital-executive-v1-writes-first.md §4), and gets the
//! conversation's thread, the person's ILK, the ICH of the connection and the medium's type: what
//! the ED keeps of a conversation (docs/ich-and-identifiers-v1.md §6.1). The way to write in it
//! stays in the node's index of conversations (§6.2). Its message then goes as any answer does
//! (row 8). The IO only opens and delivers.
//!
//! The node turns either into the identifier (docs/ich-and-identifiers-v1.md §7.1): a person's by
//! the rule of §3.5; an address it looks up as a writer's is (§3.2), and one nobody holds it
//! registers only when the request says so (`register`), which the ED's software says of an address
//! written in the message it answers. The node's own address is written to by nobody
//! (`own_address`).
//!
//! A person the node has no address of may still be someone its channel knows: a channel whose
//! contract says it finds its people by one more type of identifier (`Contract::finds_people_by`)
//! is asked who they are by the person's identifiers of that type (`Channel::find`). Whom it
//! answers enters by the writer's door, as when they write: SY.identity says whose the address is,
//! and the conversation opens only when that is the person the request named (stage 2 §4).

use std::time::Duration;

use fluxbee_sdk::identity::{
    canonical_identifier, identifier_to_write_to, stable_ich_id, PersonIdentifier,
};
use fluxbee_sdk::protocol::Message;
use serde_json::{json, Value};

use crate::channel::Channel;
use crate::control::Control;
use crate::conversations::{now_ms, Conversations};
use crate::inbound::conversation_ids;
use crate::message::{Writer, ADDRESS_MAX_BYTES};
use crate::runtime::not_running;

pub(crate) const MSG_CONVERSATION_OPEN: &str = "CONVERSATION_OPEN";
pub(crate) const MSG_CONVERSATION_OPEN_RESPONSE: &str = "CONVERSATION_OPEN_RESPONSE";

/// A `CONVERSATION_OPEN` that passed the door, waiting for the channel: the request, answered once
/// the channel opened the conversation or did not, and whom it names.
#[derive(Debug, Clone)]
pub(crate) struct OpenRequest {
    pub msg: Message,
    pub to: OpenTo,
}

/// Whom a `CONVERSATION_OPEN` names, as its door read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenTo {
    /// A person, at their address in the channel.
    Person { person: String, address: String },
    /// A person the node has no address of, whom its channel may find by `known`: their
    /// identifiers of the type the channel's contract declares. The send worker asks the channel,
    /// and whom it answers enters by the writer's door.
    Sought { person: String, known: Vec<String> },
    /// An address as text. The send worker finds who holds it before the channel opens, and
    /// registers one nobody holds only when the request says so (`register`).
    Address { address: String, register: bool },
}

/// The refusal of an address nobody holds that the request does not ask to register.
pub(crate) const NOT_REGISTERED: &str = "not_registered";
/// The refusal of a person the channel cannot write to: no address of theirs, and nobody the
/// channel finds by what identity holds of them.
pub(crate) const NO_ADDRESS: &str = "no_address";
/// The most identifiers of a person a channel is asked to find them by.
pub(crate) const FIND_BY_MAX: usize = 5;
/// How long a channel has to say who a person is.
pub(crate) const FIND_DEADLINE: Duration = Duration::from_secs(20);
/// The refusal of the node's own address.
pub(crate) const OWN_ADDRESS: &str = "own_address";

/// Whether `address` is `own`, the node's own address in `channel`: as identity writes and looks up
/// two identifiers of the channel's type, letter case aside.
pub(crate) fn is_own_address(channel: &str, own: &str, address: &str) -> bool {
    match (
        canonical_identifier(channel, own),
        canonical_identifier(channel, address),
    ) {
        (Some(own), Some(address)) => own.eq_ignore_ascii_case(&address),
        _ => own.trim().eq_ignore_ascii_case(address.trim()),
    }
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

/// Whether `value` is an ILK's id, `ilk:<uuid>`: what identity's shared memory is read with.
pub(crate) fn is_ilk_id(value: &str) -> bool {
    value
        .strip_prefix("ilk:")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}

impl<C: Channel> Control<C> {
    /// The door of a `CONVERSATION_OPEN`: its sender is the IO's `io.dst_node` (stage 2 §5), the
    /// channel runs, and the request names one of two: a person, or an address, whose holder the
    /// send worker finds, and registers when `register` says so and nobody holds it
    /// (docs/digital-executive-v1-writes-first.md §4).
    ///
    /// A person is written to at the identifier of the channel's type that this IO's tenant sees:
    /// `identifiers` gives the person's, read from identity's shared memory and never asked of
    /// SY.identity, and the SDK's `identifier_to_write_to` picks one by the rule of
    /// docs/ich-and-identifiers-v1.md §3.5.
    pub fn open_request(
        &self,
        msg: &Message,
        identifiers: impl FnOnce(&str) -> Result<Vec<PersonIdentifier>, String>,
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
                    to: OpenTo::Address {
                        address: open_address(address)?,
                        register: msg.payload.get("register").and_then(Value::as_bool)
                            == Some(true),
                    },
                })
            }
            _ => {
                return Err(refused(
                    "invalid_request",
                    "the request names either a person_ilk ('ilk:<uuid>') or an address",
                ))
            }
        };
        if !is_ilk_id(person) {
            return Err(refused(
                "invalid_request",
                "the person_ilk is not 'ilk:<uuid>'",
            ));
        }
        let identifiers = identifiers(person).map_err(|error| {
            refused(
                "identity_unavailable",
                format!("identity's shared memory was not read: {error}"),
            )
        })?;
        let tenant = self.settings.tenant.as_deref().unwrap_or_default();
        let to = person_to(
            person,
            &identifiers,
            self.contract.channel(),
            self.contract.finds_by(),
            tenant,
        )?;
        Ok(OpenRequest {
            msg: msg.clone(),
            to,
        })
    }
}

/// Where `person`, whom a `CONVERSATION_OPEN` names, is written to in `channel` by an IO of
/// `tenant`, from `identifiers`, what identity holds of them: at their address of the channel's
/// type (docs/ich-and-identifiers-v1.md §3.5); else, when the channel finds its people by one more
/// type (`finds_by`), someone to ask the channel for by their identifiers of that type; else
/// `no_address`.
pub(crate) fn person_to(
    person: &str,
    identifiers: &[PersonIdentifier],
    channel: &str,
    finds_by: Option<&str>,
    tenant: &str,
) -> Result<OpenTo, OpenRefused> {
    if let Some(held) = identifier_to_write_to(identifiers, channel, tenant) {
        return Ok(OpenTo::Person {
            person: person.to_string(),
            address: held.identifier.clone(),
        });
    }
    let known = finds_by
        .map(|id_type| identifiers_to_find_by(identifiers, id_type, tenant))
        .unwrap_or_default();
    if known.is_empty() {
        return Err(refused(
            NO_ADDRESS,
            format!("{person} has no address in {channel} this IO can write to"),
        ));
    }
    Ok(OpenTo::Sought {
        person: person.to_string(),
        known,
    })
}

/// A person's identifiers of the type `id_type` that an IO of `tenant` sees, the installation's
/// and its own, in the order it would write to them (the SDK's `identifier_to_write_to`, the one
/// rule of docs/ich-and-identifiers-v1.md §3.5), each once, letter case aside, `FIND_BY_MAX` at
/// most: what a channel is asked to find the person by.
fn identifiers_to_find_by(
    identifiers: &[PersonIdentifier],
    id_type: &str,
    tenant: &str,
) -> Vec<String> {
    let mut left = identifiers.to_vec();
    let mut known: Vec<String> = Vec::new();
    while known.len() < FIND_BY_MAX {
        let Some(next) = identifier_to_write_to(&left, id_type, tenant).cloned() else {
            break;
        };
        left.retain(|held| held != &next);
        if !known
            .iter()
            .any(|held| held.eq_ignore_ascii_case(&next.identifier))
        {
            known.push(next.identifier);
        }
    }
    known
}

/// Asks the running `instance` who `person` is in its channel, by `known`, their identifiers of
/// the type `finds_by` its contract declares, within `deadline`: whom it answers, checked
/// (`checked_find`). `no_address` when it finds nobody, `not_opened` when it could not look.
/// Nothing is sent to the person, and nothing is written yet.
pub(crate) async fn find_through<C: Channel>(
    instance: &C,
    finds_by: &str,
    person: &str,
    known: &[String],
    deadline: Duration,
) -> Result<Writer, OpenRefused> {
    match tokio::time::timeout(deadline, instance.find(known)).await {
        Err(_) => Err(refused(
            "not_opened",
            format!(
                "the channel took longer than {} s to say who {person} is",
                deadline.as_secs()
            ),
        )),
        Ok(Err(reason)) => Err(refused(
            "not_opened",
            format!("the channel could not look {person} up: {reason}"),
        )),
        Ok(Ok(None)) => Err(refused(
            NO_ADDRESS,
            format!("the channel finds nobody by {person}'s {finds_by}"),
        )),
        Ok(Ok(Some(found))) => checked_find(found, finds_by, person, known),
    }
}

/// Whom a channel answered to `find`, taken only as the skeleton asked: a person, at an address
/// identity can keep, found by one of `known`, the identifiers of the type `finds_by` it was
/// given, which it says it proves. A channel never ties an address to an identifier the person
/// does not hold: what it proves is what SY.identity finds the person by.
fn checked_find(
    found: Writer,
    finds_by: &str,
    person: &str,
    known: &[String],
) -> Result<Writer, OpenRefused> {
    if found.agent {
        return Err(refused(
            NO_ADDRESS,
            format!("whom the channel finds by {person}'s {finds_by} is a program, no person"),
        ));
    }
    let address = found.address.trim();
    if address.is_empty() || open_address(address).is_err() {
        return Err(refused(
            "not_opened",
            format!("the channel answered no address identity can keep for {person}"),
        ));
    }
    let same = |one: &str, other: &str| match (
        canonical_identifier(finds_by, one),
        canonical_identifier(finds_by, other),
    ) {
        (Some(one), Some(other)) => one.eq_ignore_ascii_case(&other),
        _ => one.trim().eq_ignore_ascii_case(other.trim()),
    };
    let proved = found.proven.as_ref().is_some_and(|proven| {
        proven.kind.trim().eq_ignore_ascii_case(finds_by)
            && known.iter().any(|held| same(held, &proven.identifier))
    });
    if !proved {
        return Err(refused(
            "not_opened",
            format!(
                "the channel did not say which {finds_by} of {person}'s it found them by, among \
                 the ones it was given"
            ),
        ));
    }
    Ok(Writer {
        address: address.to_string(),
        ..found
    })
}

/// Whether `answered`, the ILK SY.identity gave for whom the channel found, is `person`, the one
/// the request named: the same ILK, or one person by `same_person`, identity's merges (`None` when
/// they cannot be read). Anyone else is known to identity as another person, and nobody writes to
/// them in `person`'s name.
pub(crate) fn found_is(
    person: &str,
    answered: &str,
    same_person: impl FnOnce(&str, &str) -> Option<bool>,
) -> Result<(), OpenRefused> {
    if person.trim().eq_ignore_ascii_case(answered.trim())
        || same_person(person, answered) == Some(true)
    {
        return Ok(());
    }
    Err(refused(
        NO_ADDRESS,
        format!("whom the channel finds for {person} is known to identity as another person"),
    ))
}

/// Opens the conversation to `address`, `person`'s, through the running `instance`, whose own address
/// is `own`, within `deadline`: the answer's payload, with the conversation's thread, the person's
/// ILK, the node's ICH and the medium's type. How to write in it, which the channel gave, is kept in
/// `conversations` and goes in no message.
pub(crate) async fn open_through<C: Channel>(
    instance: &C,
    own: &str,
    channel: &str,
    address: &str,
    person: &str,
    conversations: &Conversations,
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
    let ids = conversation_ids(&opening.conversation, channel, own, address)
        .map_err(|error| format!("the conversation has no thread id: {error:#}"))
        .and_then(|(_, _, thread_id)| {
            stable_ich_id(channel, own)
                .map(|ich| (thread_id, ich))
                .map_err(|error| format!("the node's ICH cannot be told: {error}"))
        });
    match ids {
        Ok((thread_id, ich)) => {
            conversations.opened(&thread_id, &opening.reply, now_ms());
            json!({
                "ok": true,
                "thread_id": thread_id,
                "person_ilk": person,
                "ich": ich,
                "channel": channel,
            })
        }
        Err(why) => refused_payload(&refused("not_opened", why)),
    }
}
