//! The ED writes first (docs/digital-executive-v1-writes-first.md, FINDINGS A-114, A-475):
//! `case_write`'s `to` names whom to write to, a name or an address, as the ED knows them. The
//! software finds the person in identity's shared memory, never the model, and opens the
//! conversation through one of the ED's own connections (`CONVERSATION_OPEN`). The message goes
//! now, and the case keeps the conversation, so the person's answer falls in that thread and the
//! case shows it.
//!
//! The software reads no identifier (docs/ich-and-identifiers-v1.md §7.1): a name finds a person
//! and gives their ILK; an address is handed on as text. The connection's node turns either into
//! the identifier, and it alone says whether it has an address of the person.
//!
//! - **The ED's connections** (§2.1): the IO nodes that connect a medium as the ED, the channels
//!   the ED's ILK speaks through whose node is an IO's (A-448), one per medium. A medium is named
//!   by the type identity gives its channel (`email`, `slack`, whatever an IO node declares): no
//!   list of media lives in this software, so a new channel's IO needs no change here.
//! - **Who `to` is** (§2.2), never the ED itself: an address, a mail address, which the mailbox
//!   looks up, and registers when nobody holds it only if it is written in the message of the turn
//!   as the IO wrote it; or a name, each of whose words starts a word of a person's name, among
//!   the people of the ED's tenant. A registered person's name is theirs: someone nobody
//!   registered yet, whom identity knows by the name their medium showed, is found by it only when
//!   no registered person bears it.
//! - **The open** (§2.3): `CONVERSATION_OPEN` to a connection's node, naming the address `to` is,
//!   so the mail goes to the one written, or the person a name found, waited for up to
//!   `OPEN_WAIT`. Its answer is the conversation the case keeps, with the person's ILK.
//! - **The medium** (§2.6, decided 2026-12-29): the model may name it; with none named the
//!   software tries the medium of the turn's conversation first, then mail, then the others by
//!   name, and goes on to the next only when a connection has no address of the person
//!   (`write_order`). An address goes by mail alone. What only mail has, a subject line and an
//!   address in `to`, stays behind `MAIL_CHANNEL`.

use std::time::Duration;

use fluxbee_sdk::identity::{
    IdentityDirectory, IdentityIlkOption, REGISTRATION_STATUS_REGISTERING,
    REGISTRATION_STATUS_TEMPORARY,
};
use fluxbee_sdk::{RouterDispatcher, SystemRpcRequest};
use serde_json::{json, Value};

use crate::capabilities::CapabilityConversation;
use crate::tasks_tools::TaskTimers;

/// The request an IO opens a conversation on, and its answer (docs/io/io-skeleton-v1-stage-2.md §4).
pub const MSG_CONVERSATION_OPEN: &str = "CONVERSATION_OPEN";
pub const MSG_CONVERSATION_OPEN_RESPONSE: &str = "CONVERSATION_OPEN_RESPONSE";

/// How long the open's answer is waited for (§6): the IO opens through its send queue, within the
/// 60 s of a send.
pub const OPEN_WAIT: Duration = Duration::from_secs(60);

/// The most people a refusal of a name names (§6).
pub const TO_PEOPLE_NAMED: usize = 5;

/// What `case_write` names its refusals of `to` with (§6). `no_mailbox` is a pass's, which goes
/// to a person by mail alone.
pub const NO_MAILBOX: &str = "no_mailbox";
pub const NO_CHANNEL: &str = "no_channel";
pub const NOT_REGISTERED: &str = "not_registered";
pub const SEVERAL_PEOPLE: &str = "several_people";
pub const NO_SUCH_PERSON: &str = "no_such_person";
pub const NOT_OPENED: &str = "not_opened";

/// Mail, as identity names the type of a mailbox's ICH: the one medium this software knows by
/// name, for what only mail has (§2.6): an address in `to`, a first line that is the subject, the
/// ED's system mailbox, and a case passed to a person.
pub(crate) const MAIL_CHANNEL: &str = "email";

/// The most media a refusal or a turn's line names.
const MEDIA_NAMED: usize = 8;

/// The longest address identity keeps, as the IO's door takes it.
const ADDRESS_MAX_BYTES: usize = 255;

/// Why `to` was not written to: its code, what it says, and whether trying again may help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToRefused {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
    /// Whether the connection asked has no address of the person (its IO's `no_address`): the one
    /// refusal after which another of the ED's connections is tried (§2.6).
    pub(crate) no_address: bool,
}

fn refused(code: &'static str, message: impl Into<String>) -> ToRefused {
    ToRefused {
        code,
        message: message.into(),
        retryable: false,
        no_address: false,
    }
}

/// `not_opened`, which trying again may help.
fn not_opened(message: impl Into<String>) -> ToRefused {
    ToRefused {
        retryable: true,
        ..refused(NOT_OPENED, message)
    }
}

/// One of the ED's own connections that writes first (§2.1): the IO node that connects a medium
/// as the ED, the medium, named by the type identity gives its channel, in lowercase (`email`,
/// `slack`), and the ED's tenant, as identity holds its ILK. Its address is its node's to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub io_node: String,
    pub channel: String,
    pub tenant: String,
}

/// `no_mailbox`: the ED has no connection that writes a new mail as it.
fn no_mailbox() -> ToRefused {
    refused(
        NO_MAILBOX,
        "you have no mailbox of your own that writes first: no connection writes a new mail as \
         you. Tell whoever asked.",
    )
}

/// `no_channel`: the ED has no connection that writes first as it, on any medium.
pub fn no_connection() -> ToRefused {
    refused(
        NO_CHANNEL,
        "you have no connection of your own that writes first: no IO node connects a channel as \
         you. Tell whoever asked.",
    )
}

/// The media of `connections`, by name, as a refusal or a turn's line lists them.
fn media_named(connections: &[Connection]) -> String {
    let mut named = connections
        .iter()
        .take(MEDIA_NAMED)
        .map(|connection| connection.channel.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let more = connections.len().saturating_sub(MEDIA_NAMED);
    if more > 0 {
        named.push_str(&format!(" and {more} more"));
    }
    named
}

/// The ED's connections that write first, in identity's `directory` (§2.1): one per medium, the
/// channels `ed` speaks through whose node is an IO's (`IO.<name>@<hive>`). Of several of one
/// medium, a customer's own before the ED's system mailbox, whose IO is `system` (its config's
/// `system_mailbox`, docs/ed-system-mailbox-v1.md §1.8), then the lowest `ich_id`. Mail first,
/// then the others by their medium's name: the order `write_order` goes on by. Their tenant is the
/// ED's ILK's. None for an ILK identity does not hold.
pub fn connections_of(
    directory: &IdentityDirectory,
    ed: &str,
    system: Option<&str>,
) -> Vec<Connection> {
    let Some(held) = directory.ilk(ed) else {
        return Vec::new();
    };
    let is_system =
        |node: &str| system.is_some_and(|system| node.eq_ignore_ascii_case(system.trim()));
    let mut channels = directory
        .channels_of(ed)
        .filter(|channel| {
            let node = channel.node.trim();
            !channel.channel_type.trim().is_empty() && node.starts_with("IO.") && node.contains('@')
        })
        .collect::<Vec<_>>();
    channels.sort_by(|a, b| {
        is_system(a.node.trim())
            .cmp(&is_system(b.node.trim()))
            .then_with(|| a.ich_id.cmp(&b.ich_id))
    });
    let mut connections: Vec<Connection> = Vec::new();
    for channel in channels {
        let medium = channel.channel_type.trim().to_ascii_lowercase();
        if connections.iter().any(|have| have.channel == medium) {
            continue;
        }
        connections.push(Connection {
            io_node: channel.node.trim().to_string(),
            channel: medium,
            tenant: held.tenant_id.clone(),
        });
    }
    connections.sort_by(|a, b| {
        (a.channel != MAIL_CHANNEL)
            .cmp(&(b.channel != MAIL_CHANNEL))
            .then_with(|| a.channel.cmp(&b.channel))
    });
    connections
}

/// The ED's mailbox in identity's `directory`: its connection for mail (`connections_of`), which
/// a case passed to a person goes by. Without one, `no_mailbox`.
pub fn mailbox_of(
    directory: &IdentityDirectory,
    ed: &str,
    system: Option<&str>,
) -> Result<Connection, ToRefused> {
    connections_of(directory, ed, system)
        .into_iter()
        .find(|connection| connection.channel == MAIL_CHANNEL)
        .ok_or_else(no_mailbox)
}

/// The connections a first message is tried by, in order (§2.6), of the ED's `connections`
/// (`connections_of`):
///
/// - `by_address`, `to` is an address: mail alone, an address being a mail address. With another
///   medium `named`, `no_such_person`; with no mailbox, `no_channel`.
/// - `named`, the medium the model named: that connection alone, or `no_channel`, which names
///   those the ED has.
/// - else the medium of the turn's conversation, `turn`, when the ED has a connection of it, then
///   the others as `connections` has them: mail, then by name. `case_write` goes on to the next
///   only when one has no address of the person.
///
/// With no connection at all, `no_channel` (`no_connection`).
pub fn write_order(
    connections: &[Connection],
    named: Option<&str>,
    turn: Option<&str>,
    by_address: bool,
) -> Result<Vec<Connection>, ToRefused> {
    if connections.is_empty() {
        return Err(no_connection());
    }
    let lower = |medium: &str| medium.trim().to_ascii_lowercase();
    let named = named.map(lower).filter(|named| !named.is_empty());
    let of = |medium: &str| {
        connections
            .iter()
            .find(|connection| connection.channel == medium)
            .cloned()
    };
    if by_address {
        if let Some(named) = named.as_deref().filter(|named| *named != MAIL_CHANNEL) {
            return Err(refused(
                NO_SUCH_PERSON,
                format!(
                    "an address in `to` is a mail address and goes by {MAIL_CHANNEL}: with \
                     `channel` {named:?}, write the person's name in `to`"
                ),
            ));
        }
        return of(MAIL_CHANNEL).map(|mail| vec![mail]).ok_or_else(|| {
            refused(
                NO_CHANNEL,
                format!(
                    "an address in `to` is a mail address, and you have no {MAIL_CHANNEL} \
                     connection: your channels are {}. Write the person's name in `to`.",
                    media_named(connections)
                ),
            )
        });
    }
    if let Some(named) = named {
        return of(&named).map(|one| vec![one]).ok_or_else(|| {
            refused(
                NO_CHANNEL,
                format!(
                    "you have no {named:?} connection: your channels are {}. Name one of them \
                     in `channel`, or leave it out.",
                    media_named(connections)
                ),
            )
        });
    }
    let turn = turn.map(lower);
    let mut order = connections.to_vec();
    // Stable: the turn's medium first, the rest as they were.
    order.sort_by_key(|connection| turn.as_deref() != Some(connection.channel.as_str()));
    Ok(order)
}

/// The refusal when no connection asked has an address of the person `label` (§2.6): `tried`, the
/// media asked, in order, and `others`, the ED's media that were not, a medium having been named.
pub fn no_address_of(label: &str, tried: &[String], others: &[String]) -> ToRefused {
    let mut message = match tried {
        [one] => format!("your {one} connection has no address of {label} to write to"),
        several => format!(
            "none of your connections ({}) has an address of {label} to write to",
            several.join(", ")
        ),
    };
    if others.is_empty() {
        message.push_str(". Nothing was sent.");
    } else {
        message.push_str(&format!(
            ". Nothing was sent. Your other channels: {}: name one in `channel`, or leave it \
             out.",
            others.join(", ")
        ));
    }
    ToRefused {
        no_address: true,
        ..refused(NOT_REGISTERED, message)
    }
}

/// What a turn reads of the ED's media (§2.6): one line, when `ed` has two or more connections
/// that write first; with one there is nothing to choose, and nothing is said.
pub fn media_line(directory: &IdentityDirectory, ed: &str, system: Option<&str>) -> Option<String> {
    let connections = connections_of(directory, ed, system);
    if connections.len() < 2 {
        return None;
    }
    Some(format!(
        "Your channels to write first: {}. case_write's `channel` names one; with none, it tries \
         this conversation's first, then the others.",
        media_named(&connections)
    ))
}

/// `media_line`, with identity's directory read now through `timers`. None, with a WARN, when it
/// cannot be read: the turn goes on, and `case_write` says what it finds.
pub fn turn_media_line(timers: &TaskTimers, ed: &str, system: Option<&str>) -> Option<String> {
    match timers.directory() {
        Ok(directory) => media_line(&directory, ed, system),
        Err(err) => {
            tracing::warn!(
                node_name = %timers.node_name(),
                error = %err,
                "identity's entries could not be read: the turn does not list the ED's channels"
            );
            None
        }
    }
}

/// Whom `to` names, as the software found them (§2.2): a person a name found, by ILK, or an
/// address, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    /// The person a name found. None when `to` was an address: the mailbox finds who holds it,
    /// and its answer says who.
    pub person: Option<String>,
    /// Their name, as identity has it, when a name found them.
    pub name: Option<String>,
    /// The address `to` was, as the model wrote it: the open names it, so the mail goes to the
    /// address written, never to another of the same person's. None when `to` was a name.
    pub address: Option<String>,
    /// For an address: whether it is written in the message of the turn as the IO wrote it, and
    /// only then the mailbox registers one nobody holds; None on a turn that answers no person's
    /// message.
    pub written: Option<bool>,
}

impl Recipient {
    /// A person the software holds already, by ILK, with the name it names them by: one of a
    /// case's people, or a member of the legal entity.
    pub fn person(ilk: &str, name: &str) -> Self {
        Self {
            person: Some(ilk.to_string()),
            name: Some(name.to_string()),
            address: None,
            written: None,
        }
    }

    /// Whether `to` was an address.
    pub fn by_address(&self) -> bool {
        self.address.is_some()
    }

    /// How a case names them, by name alone (docs/ich-and-identifiers-v1.md §6.3): `Ana Lopez`, as
    /// identity has it; for an address, the name an IO node gives a writer whose medium shows
    /// none, its part before the `@`.
    pub fn line(&self) -> String {
        self.name
            .clone()
            .or_else(|| {
                self.address
                    .as_deref()
                    .and_then(crate::cases_tools::name_part)
            })
            .or_else(|| self.address.clone())
            .or_else(|| self.person.clone())
            .unwrap_or_default()
    }

    /// What `CONVERSATION_OPEN` names: the address `to` was, with whether one nobody holds is
    /// registered, or the person a name found.
    fn open_payload(&self) -> Value {
        match (&self.address, &self.person) {
            (Some(address), _) => {
                json!({"address": address, "register": self.written == Some(true)})
            }
            (None, Some(person)) => json!({"person_ilk": person}),
            (None, None) => json!({}),
        }
    }
}

/// Who `to` is (§2.2), in identity's `directory`, for the ED `ed`, of the tenant `tenant`: an
/// address when it has an `@` (`mailto:` or `email://` before it, too), else a name. `written` is
/// the message of the turn as the IO wrote it, where an address nobody holds may be written; None
/// on a task's own turn, and on a turn no IO wrote. `known` says what identity knows of a person
/// besides their name, their place in the legal entity: what tells two people of one name apart.
pub fn resolve_to(
    directory: &IdentityDirectory,
    ed: &str,
    tenant: &str,
    to: &str,
    written: Option<&str>,
    known: impl Fn(&str) -> Option<String>,
) -> Result<Recipient, ToRefused> {
    let to = to.trim();
    if to.contains('@') {
        by_address(to, written)
    } else {
        by_name(directory, ed, tenant, to, known)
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

/// `to`, an address: handed on as text, never looked up here (docs/ich-and-identifiers-v1.md
/// §7.1). The rule of 2026-12-09 is in two halves: this one says whether the address is written in
/// the message of the turn; the mailbox's node says whether someone registered it, and registers
/// one nobody holds only when it is written there.
fn by_address(to: &str, written: Option<&str>) -> Result<Recipient, ToRefused> {
    let address = to.trim_start_matches('<').trim_end_matches('>').trim();
    // As a link writes it, `mailto:`, or with its medium before it, `email://` (FINDINGS A-497).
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
    Ok(Recipient {
        person: None,
        name: None,
        address: Some(address.to_string()),
        written: written.map(|text| written_in(text, address)),
    })
}

/// The refusal of an address nobody registered that is not written in the message of the turn
/// (`written`, as `Recipient` keeps it).
fn not_registered(address: &str, written: Option<bool>) -> ToRefused {
    refused(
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
    )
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

/// A person a name may be: their ILK, their name, and whether nobody registered them yet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    ilk: String,
    name: String,
    contact: bool,
}

/// Whether nobody registered the person yet: identity knows them by the name their medium showed,
/// which they did not confirm (docs/io/io-slack-v1.md §9).
fn is_contact(ilk: &IdentityIlkOption) -> bool {
    let status = ilk.registration_status.trim();
    status == REGISTRATION_STATUS_TEMPORARY || status == REGISTRATION_STATUS_REGISTERING
}

/// `to`, a name: the one person of `tenant` it names (§2.2). Whether a connection reaches them
/// is its node's to say, at the open. Several are told apart by what identity knows of each
/// (`known`), never by an address read in identity (docs/ich-and-identifiers-v1.md §7.1).
///
/// A registered person's name is theirs: when one bears the name, the people nobody registered
/// yet are left out, so a stranger who shows a registered person's name never stands between the
/// ED and that person. With no registered person of the name, they are found by it.
fn by_name(
    directory: &IdentityDirectory,
    ed: &str,
    tenant: &str,
    to: &str,
    known: impl Fn(&str) -> Option<String>,
) -> Result<Recipient, ToRefused> {
    let words = words_of(to);
    if words.is_empty() {
        return Err(refused(
            NO_SUCH_PERSON,
            "`to` names nobody: write a name or an address",
        ));
    }
    let mut people: Vec<Named> = Vec::new();
    for ilk in &directory.ilks {
        let theirs = !directory.same_person(&ilk.ilk_id, ed)
            && ilk.tenant_id.eq_ignore_ascii_case(tenant)
            && ilk.ilk_type.trim() == "human"
            && !people
                .iter()
                .any(|named| directory.same_person(&named.ilk, &ilk.ilk_id));
        if let Some(name) = name_of(ilk).filter(|name| theirs && name_matches(&words, name)) {
            people.push(Named {
                ilk: ilk.ilk_id.clone(),
                name,
                contact: is_contact(ilk),
            });
        }
    }
    if people.iter().any(|named| !named.contact) {
        people.retain(|named| !named.contact);
    }
    people.sort_by(|a, b| (words_of(&a.name), &a.ilk).cmp(&(words_of(&b.name), &b.ilk)));
    match people.as_slice() {
        [] => Err(refused(
            NO_SUCH_PERSON,
            format!(
                "nobody of your tenant is named {to:?}: a name finds only people known by one. \
                 If you read their address in a message, write it in `to`; else ask whoever \
                 asked for it"
            ),
        )),
        [one] => Ok(Recipient {
            person: Some(one.ilk.clone()),
            name: Some(one.name.clone()),
            address: None,
            written: None,
        }),
        several => {
            let mut named = several
                .iter()
                .take(TO_PEOPLE_NAMED)
                .map(|named| match known(&named.ilk) {
                    Some(known) => format!("{} ({known})", named.name),
                    None => named.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            let more = several.len().saturating_sub(TO_PEOPLE_NAMED);
            if more > 0 {
                named.push_str(&format!(" and {more} more"));
            }
            Err(refused(
                SEVERAL_PEOPLE,
                format!(
                    "{} people are named {to:?}: {named}. Write `to` with the whole name of the \
                     one you mean, or with their address as you read it in a message, or ask \
                     which one.",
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

/// Opens the conversation with `recipient` through `connection` (§2.3): `CONVERSATION_OPEN` over
/// `router`, waited for up to `OPEN_WAIT`. The conversation the case keeps, where the message goes
/// now; or why not (`conversation_of`). Nothing is sent at the open and no message is kept, so an
/// open whose answer was lost costs nothing.
pub async fn open_conversation(
    router: &RouterDispatcher,
    connection: &Connection,
    recipient: &Recipient,
) -> Result<CapabilityConversation, ToRefused> {
    let answer = router
        .send_system_rpc(SystemRpcRequest {
            target: &connection.io_node,
            request_msg: MSG_CONVERSATION_OPEN,
            response_msg: MSG_CONVERSATION_OPEN_RESPONSE,
            payload: recipient.open_payload(),
            timeout: OPEN_WAIT,
        })
        .await
        .map_err(|err| {
            not_opened(format!(
                "your {} connection did not answer: {err}. Nothing was sent; try again.",
                connection.channel
            ))
        })?;
    conversation_of(&answer.payload, connection, recipient)
}

/// The conversation an open's answer `payload` gives: its thread, the person's ILK as the
/// connection's node found or registered them, the node, its ICH and its medium. Refused: the
/// IO's `no_address` (a person it has no address of), which another connection may still take
/// (`ToRefused::no_address`), and its `not_registered` (an address nobody holds, not written in
/// the message of the turn) are `not_registered`; its `own_address` is `no_such_person`; any
/// other refusal is `not_opened`, with the IO's words, which trying again may help unless the IO
/// refused who asks or what.
pub fn conversation_of(
    payload: &Value,
    connection: &Connection,
    recipient: &Recipient,
) -> Result<CapabilityConversation, ToRefused> {
    let by = &connection.channel;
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
            "no_address" => ToRefused {
                no_address: true,
                ..refused(
                    NOT_REGISTERED,
                    format!(
                        "your {by} connection has no address of {} to write to: {words}",
                        recipient.line()
                    ),
                )
            },
            "not_registered" => not_registered(
                recipient.address.as_deref().unwrap_or_default(),
                recipient.written,
            ),
            "own_address" => refused(
                NO_SUCH_PERSON,
                format!(
                    "{} is your own address: you do not write to yourself",
                    recipient.address.as_deref().unwrap_or("that")
                ),
            ),
            "not_allowed" | "invalid_request" => refused(
                NOT_OPENED,
                format!("your {by} connection refused to open it ({code}): {words}"),
            ),
            _ => not_opened(format!(
                "your {by} connection did not open it ({code}): {words}. Nothing was sent; try \
                 again later."
            )),
        });
    }
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    // The node answers the thread it opened, the person, and its own connection; the way a message
    // goes there stays in its index (docs/ich-and-identifiers-v1.md §6.2, §7.1).
    let (Some(thread_id), Some(ich)) = (text(payload.get("thread_id")), text(payload.get("ich")))
    else {
        return Err(not_opened(format!(
            "your {by} connection's answer has no thread or no ICH: nothing was sent; try again."
        )));
    };
    Ok(CapabilityConversation {
        thread_id,
        person_ilk: text(payload.get("person_ilk")).or_else(|| recipient.person.clone()),
        io_node: connection.io_node.clone(),
        ich: Some(ich),
        channel: text(payload.get("channel")).or_else(|| Some(connection.channel.clone())),
        takes_answer: true,
        sender_name: None,
        others_read: false,
    })
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::identity::IdentityChannel;

    use super::*;

    const ED: &str = "ilk:laura";
    const TENANT: &str = "tnt:acme";
    const MAILBOX: &str = "IO.imap.ed5nybg43t@worker1";

    fn person(ilk: &str, tenant: &str, name: &str, is_virtual: bool) -> IdentityIlkOption {
        serde_json::from_value(json!({
            "ilk_id": ilk, "tenant_id": tenant, "display_name": name, "handler_node": null,
            "registration_status": "complete", "ilk_type": "human", "virtual": is_virtual,
        }))
        .expect("an ILK")
    }

    /// Laura, an ED of Acme, with her mailbox; Ana Lopez and Ana Perez, Juan and José, of Acme;
    /// Pedro, an ED of another tenant; Bob, of another tenant. Identity's identifiers are not here:
    /// writing first reads none (docs/ich-and-identifiers-v1.md §7.1).
    fn directory() -> IdentityDirectory {
        IdentityDirectory {
            ilks: vec![
                person(ED, TENANT, "Laura Gómez", true),
                person("ilk:ana", TENANT, "Ana López", false),
                person("ilk:anap", TENANT, "Ana Perez", false),
                person("ilk:juan", TENANT, "Juan Pérez", false),
                person("ilk:jose", TENANT, "José", false),
                person("ilk:pedro", "tnt:other", "Pedro Ruiz", true),
                person("ilk:bob", "tnt:other", "Bob", false),
            ],
            channels: vec![IdentityChannel {
                ich_id: "ich:l".to_string(),
                channel_type: "email".to_string(),
                ilk_id: ED.to_string(),
                node: MAILBOX.to_string(),
            }],
            ..IdentityDirectory::default()
        }
    }

    const CHAT: &str = "IO.slack.ed5nybg43t@worker1";

    fn mailbox() -> Connection {
        mailbox_of(&directory(), ED, None).expect("a mailbox")
    }

    /// `directory`, with one more channel Laura speaks through: `node`, of the medium `medium`.
    fn with_channel(
        mut directory: IdentityDirectory,
        ich: &str,
        medium: &str,
        node: &str,
    ) -> IdentityDirectory {
        directory.channels.push(IdentityChannel {
            ich_id: ich.to_string(),
            channel_type: medium.to_string(),
            ilk_id: ED.to_string(),
            node: node.to_string(),
        });
        directory
    }

    /// Laura's connections' media, in the order they are tried.
    fn media(order: &[Connection]) -> Vec<&str> {
        order
            .iter()
            .map(|connection| connection.channel.as_str())
            .collect()
    }

    /// What identity knows of the test people besides their name: Ana Perez's place.
    fn known(ilk: &str) -> Option<String> {
        (ilk == "ilk:anap").then(|| "Compras".to_string())
    }

    fn to(to: &str, written: Option<&str>) -> Result<Recipient, ToRefused> {
        resolve_to(&directory(), ED, TENANT, to, written, known)
    }

    #[test]
    fn the_eds_mailbox_is_the_io_that_connects_its_mail() {
        assert_eq!(
            mailbox(),
            Connection {
                io_node: MAILBOX.to_string(),
                channel: "email".to_string(),
                tenant: TENANT.to_string(),
            }
        );
        let refusal = mailbox_of(&directory(), "ilk:ana", None).unwrap_err();
        assert_eq!(refusal.code, NO_MAILBOX, "Ana speaks through no channel");
        // A channel of another type and one no IO connects are no mailbox.
        for (channel_type, node) in [("slack", MAILBOX), ("email", "AI.laura@worker1")] {
            let mut other = directory();
            other.channels[0].channel_type = channel_type.to_string();
            other.channels[0].node = node.to_string();
            assert_eq!(
                mailbox_of(&other, ED, None).unwrap_err().code,
                NO_MAILBOX,
                "{channel_type} {node}"
            );
        }
        // Of two, the lowest `ich_id`.
        let mut two = directory();
        let lower = IdentityChannel {
            ich_id: "ich:a".to_string(),
            node: "IO.imap.other@worker1".to_string(),
            ..two.channels[0].clone()
        };
        two.channels.push(lower);
        assert_eq!(
            mailbox_of(&two, ED, None).expect("a mailbox").io_node,
            "IO.imap.other@worker1"
        );
        // A customer's own mailbox writes before the ED's system mailbox, whatever their
        // `ich_id`s; the system mailbox when it is the only one (docs/ed-system-mailbox-v1.md
        // §1.8).
        assert_eq!(
            mailbox_of(&two, ED, Some("IO.imap.other@worker1"))
                .expect("a mailbox")
                .io_node,
            MAILBOX
        );
        assert_eq!(
            mailbox_of(&directory(), ED, Some(MAILBOX))
                .expect("a mailbox")
                .io_node,
            MAILBOX
        );
    }

    /// §2.1: the ED's connections are one per medium, named by the type identity gives each
    /// channel, whatever it is: mail first, then the others by name. No list of media lives here.
    #[test]
    fn the_eds_connections_are_one_per_medium() {
        assert_eq!(media(&connections_of(&directory(), ED, None)), ["email"]);
        assert!(connections_of(&directory(), "ilk:ana", None).is_empty());
        assert!(connections_of(&directory(), "ilk:nobody", None).is_empty());
        let several = with_channel(directory(), "ich:s", "Slack", CHAT);
        let several = with_channel(several, "ich:w", "whatsapp", "IO.wapp.ed5nybg43t@worker1");
        // A second connection of a medium is not one more medium: the lowest `ich_id` is its.
        let several = with_channel(several, "ich:a", "slack", "IO.slack.other@worker1");
        // No IO connects it: it writes nothing first.
        let several = with_channel(several, "ich:x", "sms", "AI.laura@worker1");
        let connections = connections_of(&several, ED, None);
        assert_eq!(media(&connections), ["email", "slack", "whatsapp"]);
        assert_eq!(connections[1].io_node, "IO.slack.other@worker1");
        assert!(connections
            .iter()
            .all(|connection| connection.tenant == TENANT));
        // The ED with a chat alone has no mailbox, and still a connection that writes first.
        let mut chat_alone = directory();
        chat_alone.channels[0].channel_type = "slack".to_string();
        chat_alone.channels[0].node = CHAT.to_string();
        assert_eq!(media(&connections_of(&chat_alone, ED, None)), ["slack"]);
        assert_eq!(
            mailbox_of(&chat_alone, ED, None).unwrap_err().code,
            NO_MAILBOX
        );
    }

    /// §2.6: the medium is the one the model names, alone; with none named, the turn's
    /// conversation's first, then mail, then the others by name. An address goes by mail alone.
    #[test]
    fn a_first_message_is_tried_by_the_turns_medium_then_the_others() {
        let several = with_channel(directory(), "ich:s", "slack", CHAT);
        let several = with_channel(several, "ich:w", "whatsapp", "IO.wapp.ed5nybg43t@worker1");
        let connections = connections_of(&several, ED, None);
        let order = |named: Option<&str>, turn: Option<&str>, by_address: bool| {
            write_order(&connections, named, turn, by_address)
        };
        for (turn, tried) in [
            (None, ["email", "slack", "whatsapp"]),
            (Some("email"), ["email", "slack", "whatsapp"]),
            (Some(" Slack "), ["slack", "email", "whatsapp"]),
            (Some("whatsapp"), ["whatsapp", "email", "slack"]),
            // A medium the ED has no connection of, the internal path among them.
            (Some("telegram"), ["email", "slack", "whatsapp"]),
        ] {
            assert_eq!(
                media(&order(None, turn, false).expect("an order")),
                tried,
                "{turn:?}"
            );
        }
        // Named: that one alone, whatever the turn's; an empty name is none.
        assert_eq!(
            media(&order(Some(" SLACK "), Some("email"), false).expect("slack")),
            ["slack"]
        );
        assert_eq!(
            media(&order(Some("  "), Some("slack"), false).expect("an order")),
            ["slack", "email", "whatsapp"]
        );
        let none = order(Some("telegram"), None, false).unwrap_err();
        assert_eq!(none.code, NO_CHANNEL);
        assert!(
            none.message
                .contains("your channels are email, slack, whatsapp"),
            "{}",
            none.message
        );
        // An address is a mail address.
        assert_eq!(
            media(&order(None, Some("slack"), true).expect("mail")),
            ["email"]
        );
        assert_eq!(
            media(&order(Some("email"), Some("slack"), true).expect("mail")),
            ["email"]
        );
        assert_eq!(
            order(Some("slack"), None, true).unwrap_err().code,
            NO_SUCH_PERSON
        );
        let mut chat_alone = directory();
        chat_alone.channels[0].channel_type = "slack".to_string();
        chat_alone.channels[0].node = CHAT.to_string();
        let chat_alone = connections_of(&chat_alone, ED, None);
        assert_eq!(
            write_order(&chat_alone, None, None, true).unwrap_err().code,
            NO_CHANNEL
        );
        // No connection at all.
        let refusal = write_order(&[], None, Some("email"), false).unwrap_err();
        assert_eq!((refusal.code, refusal.retryable), (NO_CHANNEL, false));
    }

    /// §2.6: a turn reads its ED's media in one line, only when there is more than one to choose
    /// from; a refusal for want of an address names what was tried and what else there is.
    #[test]
    fn a_turn_lists_the_eds_media_when_there_are_several() {
        assert_eq!(media_line(&directory(), ED, None), None);
        let several = with_channel(directory(), "ich:s", "slack", CHAT);
        assert_eq!(
            media_line(&several, ED, None).as_deref(),
            Some(
                "Your channels to write first: email, slack. case_write's `channel` names one; \
                 with none, it tries this conversation's first, then the others."
            )
        );
        let tried = ["slack".to_string(), "email".to_string()];
        let nowhere = no_address_of("Ana López", &tried, &[]);
        assert_eq!((nowhere.code, nowhere.no_address), (NOT_REGISTERED, true));
        assert_eq!(
            nowhere.message,
            "none of your connections (slack, email) has an address of Ana López to write to. \
             Nothing was sent."
        );
        let named = no_address_of("Ana López", &tried[..1], &tried[1..]);
        assert_eq!(
            named.message,
            "your slack connection has no address of Ana López to write to. Nothing was sent. \
             Your other channels: email: name one in `channel`, or leave it out."
        );
    }

    /// §2.2: a name is matched among the people of the ED's tenant, each word of `to` starting a
    /// word of the name, case and accents aside. It gives the person's ILK and no address: the
    /// mailbox's node finds where to write.
    #[test]
    fn a_name_is_one_person_of_the_tenant() {
        let ana = to("ana lop", None).expect("Ana Lopez");
        assert_eq!(ana.person.as_deref(), Some("ilk:ana"));
        assert_eq!(ana.address, None);
        assert!(!ana.by_address());
        assert_eq!(ana.line(), "Ana López");
        assert_eq!(ana.open_payload(), json!({"person_ilk": "ilk:ana"}));
        assert_eq!(
            to("JUAN", None).expect("Juan").person.as_deref(),
            Some("ilk:juan")
        );
        assert_eq!(
            to("jose", None).expect("José").person.as_deref(),
            Some("ilk:jose")
        );

        // Several people of one name are told apart by what identity knows of each, never by an
        // address (docs/ich-and-identifiers-v1.md §7.1).
        let several = to("Ana", None).unwrap_err();
        assert_eq!(several.code, SEVERAL_PEOPLE);
        assert!(
            several
                .message
                .contains("2 people are named \"Ana\": Ana López, Ana Perez (Compras)."),
            "{}",
            several.message
        );
        assert!(!several.message.contains('@'), "{}", several.message);
        // The ED itself, people of another tenant and nobody are no one to write to.
        for nobody in ["Carlos", "Bob", "Pedro", "Laura", "Mariana", "   "] {
            assert_eq!(
                to(nobody, None).unwrap_err().code,
                NO_SUCH_PERSON,
                "{nobody}"
            );
        }
        // An ILK merged into another is the same person: found once, and never the ED itself.
        let mut merged = directory();
        merged
            .ilks
            .push(person("ilk:ana-old", TENANT, "Ana López", false));
        merged.aliases.insert("ilk:ana-old", "ilk:ana");
        merged
            .ilks
            .push(person("ilk:laura-old", TENANT, "Laura Gómez", true));
        merged.aliases.insert("ilk:laura-old", ED);
        let one = resolve_to(&merged, ED, TENANT, "ana lopez", None, known).expect("one Ana");
        assert_eq!(one.person.as_deref(), Some("ilk:ana"));
        assert_eq!(
            resolve_to(&merged, ED, TENANT, "laura", None, known)
                .unwrap_err()
                .code,
            NO_SUCH_PERSON
        );
    }

    /// Someone nobody registered yet is known by the name their medium showed: a name finds
    /// them when no registered person bears it, and several of them are told apart as registered
    /// people are. A registered person's name is theirs: a stranger who shows it is left out, so
    /// the name still reaches the person, and never answers "several" for good.
    #[test]
    fn a_registered_persons_name_wins_over_a_contacts() {
        let contact = |ilk: &str, name: &str, status: &str| -> IdentityIlkOption {
            let mut one = person(ilk, TENANT, name, false);
            one.registration_status = status.to_string();
            one
        };
        let mut people = directory();
        people
            .ilks
            .push(contact("ilk:pedro-c", "Pedro Ruiz", "temporary"));
        people
            .ilks
            .push(contact("ilk:nora-c", "Nora Imprenta", "registering"));
        people
            .ilks
            .push(contact("ilk:ana-c", "Ana López", "temporary"));
        let find =
            |people: &IdentityDirectory, to: &str| resolve_to(people, ED, TENANT, to, None, known);
        for (to, ilk) in [("pedro", "ilk:pedro-c"), ("nora imp", "ilk:nora-c")] {
            let found = find(&people, to).expect("a contact, by the name their medium showed");
            assert_eq!(found.person.as_deref(), Some(ilk), "{to}");
            assert_eq!(found.open_payload(), json!({ "person_ilk": ilk }));
        }
        // Ana López is registered: the stranger who shows her name is not found by it.
        assert_eq!(
            find(&people, "ana lopez")
                .expect("the registered Ana")
                .person
                .as_deref(),
            Some("ilk:ana")
        );
        let several = find(&people, "Ana").unwrap_err();
        assert_eq!(several.code, SEVERAL_PEOPLE);
        assert!(
            several.message.contains("2 people are named \"Ana\""),
            "{}",
            several.message
        );
        // Two contacts of one name, and no registered person of it: several, as anyone.
        people
            .ilks
            .push(contact("ilk:pedro-d", "Pedro Ruiz", "temporary"));
        assert_eq!(find(&people, "pedro").unwrap_err().code, SEVERAL_PEOPLE);
        // Once one of them registers, the name is theirs.
        people
            .ilks
            .iter_mut()
            .find(|one| one.ilk_id == "ilk:pedro-d")
            .expect("Pedro")
            .registration_status = "complete".to_string();
        assert_eq!(
            find(&people, "pedro").expect("Pedro").person.as_deref(),
            Some("ilk:pedro-d")
        );
    }

    /// §2.2: an address is handed on as text, with whether it is written in the turn's message;
    /// nothing is looked up here.
    #[test]
    fn an_address_is_handed_on_as_text() {
        let ana = to(" <Ana@Papelera.example> ", None).expect("an address");
        assert_eq!(ana.person, None);
        assert_eq!(ana.address.as_deref(), Some("Ana@Papelera.example"));
        assert!(ana.by_address());
        assert_eq!(ana.line(), "Ana");
        assert_eq!(
            ana.open_payload(),
            json!({"address": "Ana@Papelera.example", "register": false})
        );
        // With its medium before it, or as a link writes it (FINDINGS A-497).
        for written_as in [
            "email://ana@papelera.example",
            "mailto:ana@papelera.example",
        ] {
            let bare = to(written_as, None).expect("an address");
            assert_eq!(bare.address.as_deref(), Some("ana@papelera.example"));
        }

        let written = "Subject: Presupuesto\nFrom: Juan Pérez <juan@acme.example>\n\nPedile \
                       presupuesto a ventas@papelera.example.";
        let ventas = to("ventas@papelera.example", Some(written)).expect("written in the mail");
        assert_eq!(
            (ventas.written, ventas.line()),
            (Some(true), "ventas".to_string())
        );
        assert_eq!(
            ventas.open_payload(),
            json!({"address": "ventas@papelera.example", "register": true})
        );
        for (address, why) in [
            ("ventas@otra.example", "not written there"),
            ("entas@papelera.example", "a part of an address is not one"),
        ] {
            let other = to(address, Some(written)).expect("an address");
            assert_eq!(other.written, Some(false), "{why}");
            assert_eq!(other.open_payload()["register"], false, "{why}");
        }
        let on_a_task = to("ventas@papelera.example", None).expect("an address");
        assert_eq!(on_a_task.written, None, "on a task's own turn");
        for address in ["ana@", "@papelera.example", "ana@papelera"] {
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

    /// §2.3: the open's answer is the case's conversation, with the person the mailbox found; the
    /// IO's `no_address` and `not_registered` are `not_registered`, its `own_address`
    /// `no_such_person`, any other refusal `not_opened`.
    #[test]
    fn the_opens_answer_is_the_cases_conversation() {
        let ana = to("Ana López", None).expect("Ana");
        let opened = json!({
            "ok": true, "thread_id": "thread:sha256:nuevo", "person_ilk": "ilk:ana",
            "ich": "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab", "channel": "email"
        });
        let conversation = conversation_of(&opened, &mailbox(), &ana).expect("a conversation");
        assert_eq!(
            conversation,
            CapabilityConversation {
                thread_id: "thread:sha256:nuevo".to_string(),
                person_ilk: Some("ilk:ana".to_string()),
                io_node: MAILBOX.to_string(),
                channel: Some("email".to_string()),
                ich: Some("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab".to_string()),
                takes_answer: true,
                sender_name: None,
                others_read: false,
            }
        );
        // An address: who holds it is the mailbox's answer.
        let by_address = to("ana@papelera.example", None).expect("an address");
        let conversation =
            conversation_of(&opened, &mailbox(), &by_address).expect("a conversation");
        assert_eq!(conversation.person_ilk.as_deref(), Some("ilk:ana"));

        let refusal = |recipient: &Recipient, code: &str| {
            conversation_of(
                &json!({"ok": false, "error": {"code": code, "message": "scripted"}}),
                &mailbox(),
                recipient,
            )
            .unwrap_err()
        };
        // The one refusal another connection may still take.
        let no_address = refusal(&ana, "no_address");
        assert_eq!(
            (no_address.code, no_address.no_address),
            (NOT_REGISTERED, true)
        );
        assert!(
            no_address
                .message
                .contains("your email connection has no address of Ana López"),
            "{}",
            no_address.message
        );
        let busy = refusal(&ana, "node_busy");
        assert_eq!(
            (busy.code, busy.retryable, busy.no_address),
            (NOT_OPENED, true, false)
        );
        // A node that does not say its medium: the connection's.
        let silent = json!({"ok": true, "thread_id": "thread:x", "ich": "ich:x"});
        let chat = Connection {
            io_node: CHAT.to_string(),
            channel: "slack".to_string(),
            tenant: TENANT.to_string(),
        };
        let by_chat = conversation_of(&silent, &chat, &ana).expect("a conversation");
        assert_eq!(
            (by_chat.channel.as_deref(), by_chat.io_node.as_str()),
            (Some("slack"), CHAT)
        );
        let other = refusal(&ana, "not_allowed");
        assert_eq!((other.code, other.retryable), (NOT_OPENED, false));
        let threadless = conversation_of(&json!({"ok": true}), &mailbox(), &ana).unwrap_err();
        assert_eq!(threadless.code, NOT_OPENED);

        // The node's half of the rule of 2026-12-09: nobody registered the address.
        let message = "Pedile presupuesto a ventas@papelera.example.";
        let unwritten = to("otra@papelera.example", Some(message)).expect("an address");
        let not_there = refusal(&unwritten, "not_registered");
        assert_eq!(not_there.code, NOT_REGISTERED);
        assert!(
            not_there
                .message
                .contains("not written in the message you are answering"),
            "{}",
            not_there.message
        );
        let on_a_task = refusal(&by_address, "not_registered");
        assert_eq!(on_a_task.code, NOT_REGISTERED);
        assert!(
            on_a_task
                .message
                .contains("this turn answers no person's message"),
            "{}",
            on_a_task.message
        );
        let own = refusal(&by_address, "own_address");
        assert_eq!(own.code, NO_SUCH_PERSON);
        assert!(own.message.contains("your own address"), "{}", own.message);
    }
}
