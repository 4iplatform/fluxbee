//! The ED writes first (docs/digital-executive-v1-writes-first.md, FINDINGS A-114, A-475):
//! `case_write`'s `to` names whom to write to, a name or an address, as the ED knows them. The
//! software finds the person in identity's shared memory, never the model, and opens the
//! conversation through the ED's own mailbox (`CONVERSATION_OPEN`). The message goes now, and the
//! case keeps the conversation, so the person's answer falls in that thread and the case shows it.
//!
//! - **The ED's mailbox** (§2.1): the IO node that owns the ED's own mail address, the ICH entry
//!   of the ED's ILK whose `owner_l2_name` is an IO's (A-448). Mail alone in v1.
//! - **Who `to` is** (§2.2), never the ED itself: an address, held by a person in SY.identity's
//!   order, or, held by nobody, written in the message of the turn as the IO wrote it; or a name,
//!   each of whose words starts a word of a person's name, among the people of the ED's tenant whom
//!   the mailbox reaches.
//! - **The open** (§2.3): `CONVERSATION_OPEN` to the mailbox, naming the address `to` is, so the
//!   mail goes to the one written, or the person a name found, waited for up to `OPEN_WAIT`. Its
//!   answer is the conversation the case keeps.

use std::time::Duration;

use fluxbee_sdk::identity::{person_address, IdentityIchOption, IdentityIlkOption};
use fluxbee_sdk::{RouterDispatcher, SystemRpcRequest, DEFAULT_ROOT_TENANT_ID};
use serde_json::{json, Value};

use crate::capabilities::CapabilityConversation;

/// The request an IO opens a conversation on, and its answer (docs/io/io-skeleton-v1-stage-2.md §4).
pub const MSG_CONVERSATION_OPEN: &str = "CONVERSATION_OPEN";
pub const MSG_CONVERSATION_OPEN_RESPONSE: &str = "CONVERSATION_OPEN_RESPONSE";

/// How long the open's answer is waited for (§6): the IO opens through its send queue, within the
/// 60 s of a send.
pub const OPEN_WAIT: Duration = Duration::from_secs(60);

/// The most people a refusal of a name names (§6).
pub const TO_PEOPLE_NAMED: usize = 5;

/// What `case_write` names its refusals of `to` with (§6).
pub const NO_MAILBOX: &str = "no_mailbox";
pub const NOT_REGISTERED: &str = "not_registered";
pub const SEVERAL_PEOPLE: &str = "several_people";
pub const NO_SUCH_PERSON: &str = "no_such_person";
pub const NOT_OPENED: &str = "not_opened";

/// The channel the ED writes first on in v1 (§2.1), and a Fluxbee Cloud login's, whose address is
/// the account's mail.
const MAIL_CHANNEL: &str = "email";
const CLOUD_CHANNEL: &str = "cloud";

/// The longest address identity keeps, as the IO's door takes it.
const ADDRESS_MAX_BYTES: usize = 255;

/// Why `to` was not written to: its code, what it says, and whether trying again may help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToRefused {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

fn refused(code: &'static str, message: impl Into<String>) -> ToRefused {
    ToRefused {
        code,
        message: message.into(),
        retryable: false,
    }
}

/// `not_opened`, which trying again may help.
fn not_opened(message: impl Into<String>) -> ToRefused {
    ToRefused {
        code: NOT_OPENED,
        message: message.into(),
        retryable: true,
    }
}

/// The ED's own mailbox (§2.1): the IO node that owns its mail address, that address, and the ED's
/// tenant, as identity holds its ILK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub io_node: String,
    pub address: String,
    pub tenant: String,
}

/// The ED's mailbox in identity's entries `options`: a mail address held by `ed`, enabled, whose
/// owner is an IO node (`IO.<name>@<hive>`); the primary first, then the lowest `ich_id`. Without
/// one, `no_mailbox`.
pub fn mailbox_of(options: &[IdentityIchOption], ed: &str) -> Result<Mailbox, ToRefused> {
    options
        .iter()
        .filter(|option| option.enabled && option.channel_type.eq_ignore_ascii_case(MAIL_CHANNEL))
        .filter_map(|option| {
            let io_node = option
                .owner_l2_name
                .as_deref()
                .map(str::trim)
                .filter(|node| node.starts_with("IO.") && node.contains('@'))?;
            let held = option
                .ilks
                .iter()
                .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(ed))?;
            Some((option, io_node, held))
        })
        .min_by(|(a, ..), (b, ..)| (!a.is_primary, &a.ich_id).cmp(&(!b.is_primary, &b.ich_id)))
        .map(|(option, io_node, held)| Mailbox {
            io_node: io_node.to_string(),
            address: option.address.clone(),
            tenant: held.tenant_id.clone(),
        })
        .ok_or_else(|| {
            refused(
                NO_MAILBOX,
                "you have no mailbox of your own that writes first: no connection writes a new \
                 mail as you. Tell whoever asked.",
            )
        })
}

/// Whom `to` names, as the software found them (§2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    /// The person identity holds; None for an address nobody holds yet, which the mailbox
    /// registers as it registers someone new who writes.
    pub person: Option<String>,
    /// Their name, as identity has it.
    pub name: Option<String>,
    /// The address the conversation is opened to.
    pub address: String,
    /// Whether `to` was an address: the open names it then, so the mail goes to the address
    /// written, never to another of the same person's.
    pub by_address: bool,
}

impl Recipient {
    /// How a case names them: `Ana Lopez (ana@papelera.example)`, or the address alone.
    pub fn line(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} ({})", self.address),
            None => self.address.clone(),
        }
    }

    /// What `CONVERSATION_OPEN` names: the address `to` was, or the person a name found.
    fn open_payload(&self) -> Value {
        match (&self.person, self.by_address) {
            (Some(person), false) => json!({"person_ilk": person}),
            _ => json!({"address": self.address}),
        }
    }
}

/// Who `to` is (§2.2), in identity's entries `options`, for the ED `ed`, whose mailbox is
/// `mailbox`: an address when it has an `@` (`mailto:` or an ICH's `email://` before it, too), else
/// a name. `written` is the message of the turn as the IO wrote it, where an address nobody holds
/// may be written; None on a task's own turn, and on a turn no IO wrote.
pub fn resolve_to(
    options: &[IdentityIchOption],
    ed: &str,
    mailbox: &Mailbox,
    to: &str,
    written: Option<&str>,
) -> Result<Recipient, ToRefused> {
    let to = to.trim();
    if to.contains('@') {
        by_address(options, ed, &mailbox.tenant, to, written)
    } else {
        by_name(options, ed, &mailbox.tenant, to)
    }
}

/// The person's name, as identity has it, when it has one.
fn name_of(ilk: &IdentityIlkOption) -> Option<String> {
    ilk.display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// `to`, an address: its holder, or the address alone when nobody holds it and it is written in
/// the message of the turn.
fn by_address(
    options: &[IdentityIchOption],
    ed: &str,
    tenant: &str,
    to: &str,
    written: Option<&str>,
) -> Result<Recipient, ToRefused> {
    let address = to.trim_start_matches('<').trim_end_matches('>').trim();
    // As a link writes it, `mailto:`, or as an ICH does, `email://` (FINDINGS A-497).
    let address = ["mailto:", "email://"]
        .iter()
        .find_map(|prefix| address.strip_prefix(prefix))
        .unwrap_or(address);
    if !is_mail_address(address) {
        return Err(refused(
            NO_SUCH_PERSON,
            format!(
                "{to:?} is no mail address: write the address as it is written, \
                 `name@domain.example`, or the person's name"
            ),
        ));
    }
    match holder(options, address, tenant) {
        Some(holder) if holder.ilk_id.eq_ignore_ascii_case(ed) => Err(refused(
            NO_SUCH_PERSON,
            format!("{address} is your own address: you do not write to yourself"),
        )),
        Some(holder) => Ok(Recipient {
            person: Some(holder.ilk_id.clone()),
            name: name_of(holder),
            address: address.to_string(),
            by_address: true,
        }),
        None if written.is_some_and(|text| written_in(text, address)) => Ok(Recipient {
            person: None,
            name: None,
            address: address.to_string(),
            by_address: true,
        }),
        None => Err(refused(
            NOT_REGISTERED,
            match written {
                Some(_) => format!(
                    "nobody registered {address}, and it is not written in the message you are \
                     answering: an address nobody registered goes only if it is written there. \
                     Ask for it there, or write to someone registered."
                ),
                None => format!(
                    "nobody registered {address}, and this turn answers no person's message: an \
                     address nobody registered goes only if it is written in the message of \
                     whoever asks."
                ),
            },
        )),
    }
}

/// Who holds `address` in identity's entries, in SY.identity's order, as an arrival's writer is
/// found (the IO's `known_writer`): an ED's mail address, in the root scope; a Fluxbee Cloud login;
/// then a mail address of `tenant`.
fn holder<'a>(
    options: &'a [IdentityIchOption],
    address: &str,
    tenant: &str,
) -> Option<&'a IdentityIlkOption> {
    held_by(
        options,
        MAIL_CHANNEL,
        DEFAULT_ROOT_TENANT_ID,
        address,
        |ilk| ilk.is_virtual,
    )
    .or_else(|| {
        held_by(
            options,
            CLOUD_CHANNEL,
            DEFAULT_ROOT_TENANT_ID,
            address,
            |ilk| ilk.ilk_type.trim() == "human",
        )
    })
    .or_else(|| held_by(options, MAIL_CHANNEL, tenant, address, |_| true))
}

/// The ILK that holds `address` as a channel of type `channel` in `scope`, one that `fits`.
fn held_by<'a>(
    options: &'a [IdentityIchOption],
    channel: &str,
    scope: &str,
    address: &str,
    fits: fn(&IdentityIlkOption) -> bool,
) -> Option<&'a IdentityIlkOption> {
    options
        .iter()
        .filter(|option| {
            option.channel_type.eq_ignore_ascii_case(channel)
                && option.scope.eq_ignore_ascii_case(scope)
                && option.address.trim().eq_ignore_ascii_case(address)
        })
        .find_map(|option| option.ilks.iter().find(|ilk| fits(ilk)))
}

/// Whether `address` is a mail address one can write to: `local@domain`, the domain with a dot
/// inside, at most `ADDRESS_MAX_BYTES`, with no space or control character.
fn is_mail_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    address.len() <= ADDRESS_MAX_BYTES
        && !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !address.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether `address` is written in `text`, whole, letter case aside: what stands right before it,
/// and right after it, is no part of an address. A sentence's period after it counts as no part.
fn written_in(text: &str, address: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let address = address.to_ascii_lowercase();
    let part = |c: char| c.is_alphanumeric() || "._%+-@".contains(c);
    text.match_indices(&address).any(|(at, found)| {
        let before = text[..at].chars().next_back();
        let mut after = text[at + found.len()..].chars();
        let ends = match after.next() {
            None => true,
            Some('.') => !after.next().is_some_and(|c| c.is_alphanumeric()),
            Some(c) => !part(c),
        };
        !before.is_some_and(part) && ends
    })
}

/// A person a name may be: their ILK, their name and the address the mailbox reaches them at.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    ilk: String,
    name: String,
    address: String,
}

/// `to`, a name: the one person of `tenant` it names, among those the mailbox reaches (§2.2).
fn by_name(
    options: &[IdentityIchOption],
    ed: &str,
    tenant: &str,
    to: &str,
) -> Result<Recipient, ToRefused> {
    let words = words_of(to);
    if words.is_empty() {
        return Err(refused(
            NO_SUCH_PERSON,
            "`to` names nobody: write a name or an address",
        ));
    }
    let mut people: Vec<Named> = Vec::new();
    for ilk in options.iter().flat_map(|option| option.ilks.iter()) {
        let theirs = !ilk.ilk_id.eq_ignore_ascii_case(ed)
            && ilk.tenant_id.eq_ignore_ascii_case(tenant)
            && ilk.ilk_type.trim() == "human"
            && !people
                .iter()
                .any(|named| named.ilk.eq_ignore_ascii_case(&ilk.ilk_id));
        let Some(name) = name_of(ilk).filter(|name| theirs && name_matches(&words, name)) else {
            continue;
        };
        if let Some(address) = person_address(options, MAIL_CHANNEL, tenant, &ilk.ilk_id) {
            people.push(Named {
                ilk: ilk.ilk_id.clone(),
                name,
                address,
            });
        }
    }
    people.sort_by(|a, b| (words_of(&a.name), &a.address).cmp(&(words_of(&b.name), &b.address)));
    match people.as_slice() {
        [] => Err(refused(
            NO_SUCH_PERSON,
            format!(
                "nobody you can write to is named {to:?}: a name finds only people registered with \
                 one. If you know their address, write it in `to`; else ask whoever asked for it"
            ),
        )),
        [one] => Ok(Recipient {
            person: Some(one.ilk.clone()),
            name: Some(one.name.clone()),
            address: one.address.clone(),
            by_address: false,
        }),
        several => {
            let mut named = several
                .iter()
                .take(TO_PEOPLE_NAMED)
                .map(|named| format!("{} ({})", named.name, named.address))
                .collect::<Vec<_>>()
                .join(", ");
            let more = several.len().saturating_sub(TO_PEOPLE_NAMED);
            if more > 0 {
                named.push_str(&format!(" and {more} more"));
            }
            Err(refused(
                SEVERAL_PEOPLE,
                format!(
                    "{} people are named {to:?}: {named}. Write `to` with the address of the one \
                     you mean, or ask which one.",
                    several.len()
                ),
            ))
        }
    }
}

/// `text`'s words for a name's match: in lowercase, a Latin letter's accent left out, split at
/// anything that is no letter or digit.
pub(crate) fn words_of(text: &str) -> Vec<String> {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(unaccented)
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// A Latin letter without its accent or mark: `á` is `a`, `ñ` is `n`, `ç` is `c`.
fn unaccented(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

/// Whether each of `words` starts a word of `name`.
pub(crate) fn name_matches(words: &[String], name: &str) -> bool {
    let name_words = words_of(name);
    words.iter().all(|word| {
        name_words
            .iter()
            .any(|name_word| name_word.starts_with(word.as_str()))
    })
}

/// Opens the conversation with `recipient` through `mailbox` (§2.3): `CONVERSATION_OPEN` over
/// `router`, waited for up to `OPEN_WAIT`. The conversation the case keeps, where the message goes
/// now; or why not (`conversation_of`). For mail, nothing is sent at the open and nothing is kept, so an
/// open whose answer was lost costs nothing.
pub async fn open_conversation(
    router: &RouterDispatcher,
    mailbox: &Mailbox,
    recipient: &Recipient,
) -> Result<CapabilityConversation, ToRefused> {
    let answer = router
        .send_system_rpc(SystemRpcRequest {
            target: &mailbox.io_node,
            request_msg: MSG_CONVERSATION_OPEN,
            response_msg: MSG_CONVERSATION_OPEN_RESPONSE,
            payload: recipient.open_payload(),
            timeout: OPEN_WAIT,
        })
        .await
        .map_err(|err| {
            not_opened(format!(
                "your mailbox did not answer: {err}. Nothing was sent; try again."
            ))
        })?;
    conversation_of(&answer.payload, mailbox, recipient)
}

/// The conversation an open's answer `payload` gives: its thread, the person's ILK, the mailbox
/// and the context an answer carries. Refused: the IO's `no_address` is `not_registered`; any other
/// refusal is `not_opened`, with the IO's words, which trying again may help unless the IO refused
/// who asks or what.
pub fn conversation_of(
    payload: &Value,
    mailbox: &Mailbox,
    recipient: &Recipient,
) -> Result<CapabilityConversation, ToRefused> {
    if payload.get("ok").and_then(Value::as_bool) != Some(true) {
        let code = payload
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("no code");
        let words = payload
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        return Err(match code {
            "no_address" => refused(
                NOT_REGISTERED,
                format!(
                    "your mailbox has no address of {} to write to: {words}",
                    recipient.line()
                ),
            ),
            "not_allowed" | "invalid_request" => refused(
                NOT_OPENED,
                format!("your mailbox refused to open it ({code}): {words}"),
            ),
            _ => not_opened(format!(
                "your mailbox did not open it ({code}): {words}. Nothing was sent; try again later."
            )),
        });
    }
    let io = payload.pointer("/context/io");
    let field = |key: &str| {
        io.and_then(|io| io.get(key))
            .filter(|value| !value.is_null())
            .cloned()
    };
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let (Some(thread_id), Some(reply_target)) =
        (text(payload.get("thread_id")), field("reply_target"))
    else {
        return Err(not_opened(
            "your mailbox's answer has no thread or no reply target: nothing was sent; try again.",
        ));
    };
    Ok(CapabilityConversation {
        thread_id,
        person_ilk: text(payload.get("person_ilk")).or_else(|| recipient.person.clone()),
        io_node: mailbox.io_node.clone(),
        channel: text(io.and_then(|io| io.get("channel"))),
        entrypoint: field("entrypoint"),
        reply_target: Some(reply_target),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "ilk:laura";
    const TENANT: &str = "tnt:acme";
    const MAILBOX: &str = "IO.imap.ed5nybg43t@worker1";

    fn person(ilk: &str, tenant: &str, name: Option<&str>) -> Value {
        json!({"ilk_id": ilk, "tenant_id": tenant, "display_name": name, "handler_node": null,
               "registration_status": "complete", "ilk_type": "human"})
    }

    /// An entry held by `holder`: an ED's address enabled, as its IO serves it; a person's not, as
    /// identity makes every person's.
    fn entry(ich_id: &str, channel: &str, address: &str, scope: &str, holder: Value) -> Value {
        let enabled = holder["virtual"] == json!(true);
        json!({"ich_id": ich_id, "channel_type": channel, "address": address, "scope": scope,
               "is_primary": false, "owner_l2_name": null, "enabled": enabled, "ilks": [holder]})
    }

    /// Laura, an ED of Acme, with her mailbox; Ana Lopez and Ana Perez, Juan (a Fluxbee Cloud
    /// login) and José, of Acme; Pedro, an ED of another tenant; Bob, of another tenant.
    fn entries() -> Vec<IdentityIchOption> {
        let root = DEFAULT_ROOT_TENANT_ID;
        let mut laura = person(ED, TENANT, Some("Laura Gómez"));
        laura["virtual"] = json!(true);
        let mut mailbox = entry("ich:l", "email", "laura@ed.example", root, laura);
        mailbox["owner_l2_name"] = json!(MAILBOX);
        mailbox["is_primary"] = json!(true);
        let mut pedro = person("ilk:pedro", "tnt:other", Some("Pedro Ruiz"));
        pedro["virtual"] = json!(true);
        [
            mailbox,
            entry(
                "ich:a1",
                "email",
                "ana@papelera.example",
                TENANT,
                person("ilk:ana", TENANT, Some("Ana López")),
            ),
            entry(
                "ich:a2",
                "email",
                "ana.p@acme.example",
                TENANT,
                person("ilk:anap", TENANT, Some("Ana Perez")),
            ),
            entry(
                "ich:j",
                "cloud",
                "juan@acme.example",
                root,
                person("ilk:juan", TENANT, Some("Juan Pérez")),
            ),
            entry(
                "ich:o",
                "email",
                "jose@acme.example",
                TENANT,
                person("ilk:jose", TENANT, Some("José")),
            ),
            entry("ich:p", "email", "pedro@ed.example", root, pedro),
            entry(
                "ich:b",
                "email",
                "bob@other.example",
                "tnt:other",
                person("ilk:bob", "tnt:other", Some("Bob")),
            ),
        ]
        .into_iter()
        .map(|entry| serde_json::from_value(entry).expect("an ICH option"))
        .collect()
    }

    fn mailbox() -> Mailbox {
        mailbox_of(&entries(), ED).expect("a mailbox")
    }

    fn to(to: &str, written: Option<&str>) -> Result<Recipient, ToRefused> {
        resolve_to(&entries(), ED, &mailbox(), to, written)
    }

    #[test]
    fn the_eds_mailbox_is_the_io_that_owns_its_address() {
        assert_eq!(
            mailbox(),
            Mailbox {
                io_node: MAILBOX.to_string(),
                address: "laura@ed.example".to_string(),
                tenant: TENANT.to_string(),
            }
        );
        let refusal = mailbox_of(&entries(), "ilk:ana").unwrap_err();
        assert_eq!(refusal.code, NO_MAILBOX, "Ana's address is owned by no IO");
    }

    /// §2.2: a name is matched among the people of the ED's tenant whom the mailbox reaches, each
    /// word of `to` starting a word of the name, case and accents aside.
    #[test]
    fn a_name_is_one_person_of_the_tenant() {
        let ana = to("ana lop", None).expect("Ana Lopez");
        assert_eq!(ana.person.as_deref(), Some("ilk:ana"));
        assert_eq!(ana.line(), "Ana López (ana@papelera.example)");
        assert_eq!(ana.open_payload(), json!({"person_ilk": "ilk:ana"}));
        let juan = to("JUAN", None).expect("Juan, by his Fluxbee Cloud login");
        assert_eq!(juan.address, "juan@acme.example");
        assert_eq!(
            to("jose", None).expect("José").person.as_deref(),
            Some("ilk:jose")
        );

        let several = to("Ana", None).unwrap_err();
        assert_eq!(several.code, SEVERAL_PEOPLE);
        assert!(
            several
                .message
                .contains("Ana López (ana@papelera.example), Ana Perez (ana.p@acme.example)"),
            "{}",
            several.message
        );
        for nobody in ["Carlos", "Bob", "Pedro", "Laura", "Mariana", "   "] {
            assert_eq!(
                to(nobody, None).unwrap_err().code,
                NO_SUCH_PERSON,
                "{nobody}"
            );
        }
    }

    /// §2.2: an address is its holder's, in SY.identity's order, an ED of another tenant among
    /// them; one nobody holds goes only when written in the turn's message.
    #[test]
    fn an_address_is_its_holders_or_written_in_the_message() {
        let ana = to(" <Ana@Papelera.example> ", None).expect("Ana's address");
        assert_eq!(ana.person.as_deref(), Some("ilk:ana"));
        assert_eq!(ana.address, "Ana@Papelera.example");
        assert_eq!(
            ana.open_payload(),
            json!({"address": "Ana@Papelera.example"})
        );
        let pedro = to("pedro@ed.example", None).expect("an ED of another tenant");
        assert_eq!(pedro.person.as_deref(), Some("ilk:pedro"));
        // As an ICH writes it, as a pass names its contact (FINDINGS A-497).
        let by_ich = to("email://ana@papelera.example", None).expect("Ana's ICH");
        assert_eq!(by_ich.person.as_deref(), Some("ilk:ana"));
        assert_eq!(by_ich.address, "ana@papelera.example");

        let written = "Subject: Presupuesto\nFrom: Juan Pérez <juan@acme.example>\n\nPedile \
                       presupuesto a ventas@papelera.example.";
        let ventas = to("ventas@papelera.example", Some(written)).expect("written in the mail");
        assert_eq!(
            (ventas.person.as_deref(), ventas.line()),
            (None, "ventas@papelera.example".to_string())
        );
        assert_eq!(
            to("ventas@otra.example", Some(written)).unwrap_err().code,
            NOT_REGISTERED,
            "not written there"
        );
        assert_eq!(
            to("entas@papelera.example", Some(written))
                .unwrap_err()
                .code,
            NOT_REGISTERED,
            "a part of an address is not one"
        );
        assert_eq!(
            to("ventas@papelera.example", None).unwrap_err().code,
            NOT_REGISTERED,
            "on a task's own turn"
        );
        for address in [
            "laura@ed.example",
            "ana@",
            "@papelera.example",
            "ana@papelera",
        ] {
            assert_eq!(
                to(address, Some(written)).unwrap_err().code,
                NO_SUCH_PERSON,
                "{address}"
            );
        }
    }

    #[test]
    fn an_address_is_written_whole() {
        let text = "Escribile a <ventas@papelera.example>, o a compras@papelera.example.ar.";
        assert!(written_in(text, "ventas@papelera.example"));
        assert!(written_in(text, "COMPRAS@papelera.example.ar"));
        assert!(!written_in(text, "compras@papelera.example"));
        assert!(!written_in(text, "as@papelera.example"));
    }

    /// §2.3: the open's answer is the case's conversation; the IO's `no_address` is
    /// `not_registered`, any other refusal `not_opened`.
    #[test]
    fn the_opens_answer_is_the_cases_conversation() {
        let ana = to("Ana López", None).expect("Ana");
        let opened = json!({
            "ok": true, "thread_id": "thread:sha256:nuevo", "person_ilk": "ilk:ana",
            "context": {"io": {"channel": "email",
                "entrypoint": {"kind": "address", "id": "laura@ed.example"},
                "conversation": {"kind": "channel", "id": "<root@ed.example>"},
                "reply_target": {"kind": "mail_new", "address": "ana@papelera.example"}}}
        });
        let conversation = conversation_of(&opened, &mailbox(), &ana).expect("a conversation");
        assert_eq!(
            conversation,
            CapabilityConversation {
                thread_id: "thread:sha256:nuevo".to_string(),
                person_ilk: Some("ilk:ana".to_string()),
                io_node: MAILBOX.to_string(),
                channel: Some("email".to_string()),
                entrypoint: Some(json!({"kind": "address", "id": "laura@ed.example"})),
                reply_target: Some(json!({"kind": "mail_new", "address": "ana@papelera.example"})),
            }
        );
        let refusal = |code: &str| {
            conversation_of(
                &json!({"ok": false, "error": {"code": code, "message": "scripted"}}),
                &mailbox(),
                &ana,
            )
            .unwrap_err()
        };
        assert_eq!(refusal("no_address").code, NOT_REGISTERED);
        let busy = refusal("node_busy");
        assert_eq!((busy.code, busy.retryable), (NOT_OPENED, true));
        let other = refusal("not_allowed");
        assert_eq!((other.code, other.retryable), (NOT_OPENED, false));
        let threadless = conversation_of(&json!({"ok": true}), &mailbox(), &ana).unwrap_err();
        assert_eq!(threadless.code, NOT_OPENED);
    }
}
