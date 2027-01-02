//! A Digital Executive's place in its legal entity (docs/digital-executive-v1-layer-3.md §8, and
//! §14's step 2 with its contract).
//!
//! - **The structure** is the document of its tenant's legal entity, which identity writes as a
//!   file of the people folder (`legal-<uuid>_<hash16>.json`) and names by its hash in the identity
//!   SHM. `OrgChartSource` reads it once for each hash and keeps the last one read while a new one
//!   has not reached the hive (on a worker, some seconds after identity names it).
//! - **The people** are identity's, from the same SHM: a holder that is no active person there is
//!   gone, and their position reads as vacant (§5). A person's emails and phones are their
//!   identifiers there (step 2's contract, point 1; docs/ich-and-identifiers-v1.md §3).
//! - **The turn** carries the ED's place (`OrgChart::place_block`): its positions, their
//!   responsibilities with their limits and approvers, its boss and the chain above, and whom it is
//!   the boss of. And what the writer of the message is to it (`OrgChart::writer_relation`).
//! - **`org_chart`** (`OrgChartTool`) reads the rest: who handles what, never another position's
//!   limits or approvers. The structure is public: the ED tells anyone who asks.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fluxbee_sdk::identity::{
    legal_entity_ilk_id, list_ilks_from_hive_id, read_identity_directory_from_hive_id,
    IdentityDirectory, IdentityIlkOption, IdentityIlkSnapshot, INSTALLATION_SCOPE,
    PHONE_IDENTIFIER_TYPE,
};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::function_calling::{AgentTool, ToolCard, ToolErrorCode};
use crate::{AiSdkError, Result};

/// The tool's name.
pub const ORG_CHART_TOOL: &str = "org_chart";

/// A legal entity's document, at most (docs/digital-executive-v1-layer-3.md §3).
pub const LEGAL_ENTITY_DOCUMENT_MAX_BYTES: u64 = 1024 * 1024;

/// How much of `org_chart`'s positions one answer carries, at most; past it, `next_cursor`.
pub const ORG_CHART_PAGE_MAX_BYTES: usize = 6 * 1024;

/// How much the ED's place takes in its turn, at most; past it, a line says what was left out.
pub const PLACE_PROMPT_MAX_BYTES: usize = 8 * 1024;

/// The longest `query` `org_chart` takes.
const QUERY_MAX_CHARS: usize = 200;

/// The shortest word of a query that is matched: shorter ones (*"de"*, *"la"*) would match all.
const QUERY_WORD_MIN_CHARS: usize = 3;

/// The identity ILK type of a legal entity, and the type of a mail address among a person's
/// identifiers (a phone's is the SDK's `PHONE_IDENTIFIER_TYPE`).
const LEGAL_ENTITY_TYPE: &str = "legal_entity";
const EMAIL_TYPE: &str = "email";

/// What `org_chart` names its refusals with (its card's `errors`).
const NO_LEGAL_ENTITY: &str = "no_legal_entity";
const NOT_ON_THIS_HIVE_YET: &str = "not_on_this_hive_yet";

/// A legal entity's document, as identity writes it (docs/digital-executive-v1-layer-3.md §14,
/// step 1's contract): its name and its positions, sorted by their ids. Read leniently: identity
/// checked it whole when it wrote it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LegalEntityDocument {
    pub name: String,
    #[serde(default)]
    pub positions: Vec<Position>,
}

/// A position: the company's need, filled or not.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Position {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub reports_to: Option<String>,
    #[serde(default)]
    pub holder: Option<PositionHolder>,
    #[serde(default)]
    pub responsibilities: Vec<Responsibility>,
}

/// Who fills a position, and which of their channels may be given to a contact.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PositionHolder {
    pub ilk: String,
    #[serde(default)]
    pub contact_channels: Vec<String>,
}

/// A general responsibility: what it handles, its limits, and the position that approves beyond
/// them, or `None` for the position above.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Responsibility {
    pub id: String,
    pub text: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub limits: String,
    #[serde(default)]
    pub approver: Option<String>,
}

fn null_as_empty<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<String, D::Error> {
    Option::<String>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// A person who fills a position, as identity's SHM has them now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Person {
    pub ilk: String,
    pub name: Option<String>,
    /// A Digital Executive: a virtual person.
    pub is_ed: bool,
    /// Their emails: first the one an IO of the tenant writes to them at
    /// (`IdentityDirectory::identifier_of`), an ED's own or a person's Fluxbee Cloud account's;
    /// then their other emails, their identifiers `email` the tenant sees (FINDINGS A-503), each
    /// once.
    pub emails: Vec<String>,
    /// Their phones: their identifiers `phone` the tenant sees.
    pub phones: Vec<String>,
}

impl Person {
    /// Their name, else their ILK.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.ilk.clone())
    }
}

/// The structure of a legal entity with its people as identity has them now.
#[derive(Debug, Clone, PartialEq)]
pub struct OrgChart {
    pub name: String,
    positions: Vec<Position>,
    by_id: HashMap<String, usize>,
    /// The people who fill a position, by their ILK in lower case. A holder not here is gone.
    people: HashMap<String, Person>,
    /// The name of every human of the tenant, by their ILK in lower case: an unplaced ED's too.
    names: HashMap<String, String>,
}

/// The ED's place: the positions it fills, and from them its bosses, the chain above and whom it
/// is the boss of, each as positions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Place {
    held: Vec<usize>,
    bosses: Vec<usize>,
    chain: Vec<usize>,
    reports: Vec<usize>,
}

fn key(ilk: &str) -> String {
    ilk.trim().to_ascii_lowercase()
}

/// The identifiers of the type `id_type` that the person `ilk` holds in a scope `tenant` sees, the
/// installation's or its own, sorted, each once.
fn seen_by_tenant(
    directory: &IdentityDirectory,
    id_type: &str,
    tenant: &str,
    ilk: &str,
) -> Vec<String> {
    let mut identifiers: Vec<String> = directory
        .identifiers_of(ilk)
        .iter()
        .filter(|held| {
            held.id_type.eq_ignore_ascii_case(id_type)
                && (held.scope.eq_ignore_ascii_case(INSTALLATION_SCOPE)
                    || held.scope.eq_ignore_ascii_case(tenant))
        })
        .map(|held| held.identifier.clone())
        .collect();
    identifiers.sort();
    identifiers.dedup();
    identifiers
}

impl OrgChart {
    /// The structure `document`, with the people of `ilks` (the active ILKs of the identity SHM)
    /// and their identifiers in `directory`, of `tenant`.
    pub fn new(
        document: LegalEntityDocument,
        ilks: &[IdentityIlkOption],
        directory: &IdentityDirectory,
        tenant: &str,
    ) -> Self {
        let by_id = document
            .positions
            .iter()
            .enumerate()
            .map(|(index, position)| (position.id.clone(), index))
            .collect();
        let holders: HashSet<String> = document
            .positions
            .iter()
            .filter_map(|position| position.holder.as_ref().map(|holder| key(&holder.ilk)))
            .collect();
        let people = ilks
            .iter()
            .filter(|ilk| ilk.ilk_type.trim() == "human" && holders.contains(&key(&ilk.ilk_id)))
            .map(|ilk| {
                let mut emails: Vec<String> = directory
                    .identifier_of(&ilk.ilk_id, EMAIL_TYPE, tenant)
                    .map(str::to_string)
                    .into_iter()
                    .collect();
                for other in seen_by_tenant(directory, EMAIL_TYPE, tenant, &ilk.ilk_id) {
                    if !emails
                        .iter()
                        .any(|email| email.eq_ignore_ascii_case(&other))
                    {
                        emails.push(other);
                    }
                }
                let person = Person {
                    ilk: ilk.ilk_id.clone(),
                    name: ilk
                        .display_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(&ilk.ilk_id))
                        .map(ToString::to_string),
                    is_ed: ilk.is_virtual,
                    emails,
                    phones: seen_by_tenant(directory, PHONE_IDENTIFIER_TYPE, tenant, &ilk.ilk_id),
                };
                (key(&ilk.ilk_id), person)
            })
            .collect();
        let names = ilks
            .iter()
            .filter(|ilk| {
                ilk.ilk_type.trim() == "human" && ilk.tenant_id.eq_ignore_ascii_case(tenant)
            })
            .filter_map(|ilk| {
                let name = ilk.display_name.as_deref().map(str::trim)?;
                (!name.is_empty() && !name.eq_ignore_ascii_case(&ilk.ilk_id))
                    .then(|| (key(&ilk.ilk_id), name.to_string()))
            })
            .collect();
        Self {
            name: document.name,
            positions: document.positions,
            by_id,
            people,
            names,
        }
    }

    /// Who fills the position `index` now, or nobody: vacant, or its holder gone.
    fn holder(&self, index: usize) -> Option<&Person> {
        let holder = self.positions.get(index)?.holder.as_ref()?;
        self.people.get(&key(&holder.ilk))
    }

    fn above(&self, index: usize) -> Option<usize> {
        let up = self.positions.get(index)?.reports_to.as_deref()?;
        self.by_id.get(up).copied()
    }

    /// The positions above `index`, nearest first, that someone other than `except` fills. A
    /// cycle ends the walk.
    fn filled_above(&self, index: usize, except: Option<&str>) -> Vec<usize> {
        let mut seen = HashSet::from([index]);
        let mut out = Vec::new();
        let mut at = self.above(index);
        while let Some(up) = at {
            if !seen.insert(up) {
                break;
            }
            if let Some(holder) = self.holder(up) {
                if except.is_none_or(|except| !holder.ilk.eq_ignore_ascii_case(except)) {
                    out.push(up);
                }
            }
            at = self.above(up);
        }
        out
    }

    /// The boss of whoever fills `index`: the nearest filled position above it that someone else
    /// fills (§4).
    fn boss_of(&self, index: usize) -> Option<usize> {
        let holder = self.holder(index).map(|holder| holder.ilk.clone());
        self.filled_above(index, holder.as_deref()).first().copied()
    }

    /// The top of the structure for `ed`: every position with none above it that someone other
    /// than `ed` fills, in the structure's order (FINDINGS A-551: an ED that holds no position
    /// takes what passes its limits there, a last resort).
    fn filled_top(&self, ed: &str) -> Vec<usize> {
        (0..self.positions.len())
            .filter(|&index| self.above(index).is_none())
            .filter(|&index| {
                self.holder(index)
                    .is_some_and(|holder| !holder.ilk.eq_ignore_ascii_case(ed))
            })
            .collect()
    }

    /// The positions `ilk` fills now, in the structure's order.
    fn held_by(&self, ilk: &str) -> Vec<usize> {
        (0..self.positions.len())
            .filter(|&index| {
                self.holder(index)
                    .is_some_and(|holder| holder.ilk.eq_ignore_ascii_case(ilk))
            })
            .collect()
    }

    fn place(&self, ed: &str) -> Place {
        let held = self.held_by(ed);
        let mut place = Place {
            held: held.clone(),
            ..Place::default()
        };
        for &index in &held {
            for (nearest, up) in self.filled_above(index, Some(ed)).into_iter().enumerate() {
                let list = if nearest == 0 {
                    &mut place.bosses
                } else {
                    &mut place.chain
                };
                if !list.contains(&up) {
                    list.push(up);
                }
            }
        }
        place.chain.retain(|up| !place.bosses.contains(up));
        place.reports = (0..self.positions.len())
            .filter(|&index| !held.contains(&index) && self.holder(index).is_some())
            .filter(|&index| self.boss_of(index).is_some_and(|boss| held.contains(&boss)))
            .collect();
        place
    }

    /// The position that decides beyond the limits of `responsibility` of the position `index`:
    /// its approver, or the position above; when that one is vacant, the nearest filled one above
    /// it. With the position the structure names, for the line that says it.
    fn deciding(
        &self,
        index: usize,
        responsibility: &Responsibility,
    ) -> Option<(usize, Option<usize>)> {
        let named = match responsibility.approver.as_deref() {
            Some(approver) => self.by_id.get(approver).copied(),
            None => self.above(index),
        }?;
        let filled = if self.holder(named).is_some() {
            Some(named)
        } else {
            self.filled_above(named, None).first().copied()
        };
        Some((named, filled))
    }

    fn position_label(&self, index: usize) -> String {
        let position = &self.positions[index];
        format!("{} ({})", position.name, position.id)
    }

    /// `name (Position)` for the person who fills `index`.
    fn person_at(&self, index: usize) -> String {
        match self.holder(index) {
            Some(holder) => format!("{} ({})", holder.label(), self.positions[index].name),
            None => format!("nobody ({})", self.positions[index].name),
        }
    }

    /// The people who fill `positions`, each as `person_at` names them.
    fn people_at(&self, positions: &[usize]) -> String {
        positions
            .iter()
            .map(|&index| self.person_at(index))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The member `ilk` is (docs/digital-executive-v1-layer-3.md, step 3): someone who fills a
    /// position now, an ED or a person. None for anyone else.
    pub fn member(&self, ilk: &str) -> Option<&Person> {
        self.people
            .get(&key(ilk))
            .filter(|person| !self.held_by(&person.ilk).is_empty())
    }

    /// The member `ilk` when it is a Digital Executive other than `ed`: another ED of the legal
    /// entity.
    pub fn fellow_ed(&self, ed: &str, ilk: &str) -> Option<&Person> {
        self.member(ilk)
            .filter(|member| member.is_ed && !member.ilk.eq_ignore_ascii_case(ed.trim()))
    }

    /// The members `whom` names: by their ILK, by an email of theirs, or by name, each of whose
    /// words starts a word of their name; in the structure's order, each once.
    pub fn members_named(&self, whom: &str) -> Vec<&Person> {
        let whom = whom.trim();
        if let Some(person) = self.member(whom) {
            return vec![person];
        }
        let mut members: Vec<&Person> = Vec::new();
        for index in 0..self.positions.len() {
            if let Some(holder) = self.holder(index) {
                if !members.iter().any(|known| known.ilk == holder.ilk) {
                    members.push(holder);
                }
            }
        }
        if whom.contains('@') {
            let address = whom
                .trim_matches(|c: char| c == '<' || c == '>')
                .to_ascii_lowercase();
            members.retain(|person| {
                person
                    .emails
                    .iter()
                    .any(|email| email.eq_ignore_ascii_case(&address))
            });
            return members;
        }
        let words = words_of(whom);
        if words.is_empty() {
            return Vec::new();
        }
        members.retain(|person| {
            person.name.as_deref().is_some_and(|name| {
                let name_words = words_of(name);
                words.iter().all(|word| {
                    name_words
                        .iter()
                        .any(|name_word| name_word.starts_with(word.as_str()))
                })
            })
        });
        members
    }

    /// The names of the positions `ilk` fills, in the structure's order: `Asistente de ventas`.
    pub fn positions_of(&self, ilk: &str) -> Vec<String> {
        self.held_by(ilk)
            .into_iter()
            .map(|index| self.positions[index].name.clone())
            .collect()
    }

    /// `Laura Sur (Asistente de ventas)`: a member as the tools name them.
    pub fn member_line(&self, person: &Person) -> String {
        let positions = self.positions_of(&person.ilk);
        if positions.is_empty() {
            person.label()
        } else {
            format!("{} ({})", person.label(), positions.join(", "))
        }
    }

    /// The block of the ED `ed`'s place, ahead of the message in each turn of its conscious
    /// (docs/digital-executive-v1-layer-3.md §8). At most `PLACE_PROMPT_MAX_BYTES`.
    pub fn place_block(&self, ed: &str) -> String {
        let me = self
            .people
            .get(&key(ed))
            .map(Person::label)
            .or_else(|| self.names.get(&key(ed)).cloned())
            .unwrap_or_else(|| "this ED".to_string());
        let place = self.place(ed);
        let mut lines = vec!["Your place:".to_string()];
        if place.held.is_empty() {
            // Someone in the structure closes every decision (FINDINGS A-551): with no position,
            // whoever is at its top; with nobody there, the ED.
            let top = self.filled_top(ed);
            let beyond = if top.is_empty() {
                "Nobody fills its top: a decision beyond your limits, you take.".to_string()
            } else {
                format!(
                    "A decision beyond your limits is taken by whoever is at its top, {}: ask \
                     them (case_write by their name) and tell the person it is being decided.",
                    self.people_at(&top)
                )
            };
            lines.push(format!(
                "You are {me}, and you hold no position in {}, your legal entity: you have no boss \
                 and no responsibilities of your own. {beyond} Its structure is public: org_chart \
                 says who handles what, and you may tell anyone who asks.",
                self.name
            ));
            return bounded(lines);
        }
        lines.push(format!(
            "You are {me}, of {}, your legal entity. Its structure is public: tell anyone who asks \
             who handles what; org_chart reads it.",
            self.name
        ));
        for &index in &place.held {
            let position = &self.positions[index];
            let under = match self.above(index) {
                Some(up) => format!(", under {}", self.position_label(up)),
                None => ", at the top".to_string(),
            };
            lines.push(format!(
                "Your position: {}{under}.",
                self.position_label(index)
            ));
            for responsibility in &position.responsibilities {
                lines.push(format!(
                    "- {}: {}",
                    responsibility.id,
                    one_line(&responsibility.text)
                ));
                let limits = one_line(&responsibility.limits);
                let limits = if limits.is_empty() {
                    "none stated".to_string()
                } else {
                    limits
                };
                let beyond = match self.deciding(index, responsibility) {
                    Some((named, Some(filled))) if named == filled => {
                        format!("Beyond them, {} approves.", self.person_at(filled))
                    }
                    Some((named, Some(filled))) => format!(
                        "Beyond them, {} approves, vacant now: {} decides.",
                        self.positions[named].name,
                        self.person_at(filled)
                    ),
                    Some((named, None)) => format!(
                        "Beyond them, {} approves, and nobody fills it or a position above: \
                         you decide.",
                        self.positions[named].name
                    ),
                    None => "Nobody is above to approve beyond them: you decide.".to_string(),
                };
                lines.push(format!("  Your limits: {limits}. {beyond}"));
            }
        }
        let people = |list: &[usize]| self.people_at(list);
        // Someone in the structure closes every decision (FINDINGS A-550): a matter the ED cannot
        // move goes up to its boss, and whoever has nobody above decides.
        if place.bosses.is_empty() {
            lines.push(format!(
                "Your boss: nobody fills a position above yours. What reaches you, you decide. \
                 {STOPPING_CLOSES_NOTHING}"
            ));
        } else {
            lines.push(format!(
                "Your boss: {}. {WITHIN_LIMITS_YOU_DECIDE} A matter of yours that you cannot move \
                 forward goes up to your boss, who decides (case_write by their name). \
                 {STOPPING_CLOSES_NOTHING}",
                people(&place.bosses)
            ));
        }
        if !place.chain.is_empty() {
            lines.push(format!("Above in your chain: {}.", people(&place.chain)));
        }
        if place.reports.is_empty() {
            lines.push("You are the boss of: nobody.".to_string());
        } else {
            lines.push(format!("You are the boss of: {}.", people(&place.reports)));
        }
        lines.push(
            "What is not yours is its owner's: org_chart says whose, so tell the person who \
             handles it. A decision beyond your limits is taken by whoever approves it: ask them \
             (case_write by their name) and tell the person it is being decided."
                .to_string(),
        );
        bounded(lines)
    }

    /// Who approves beyond the limits of a capability's responsibilities, for the ED `ed`
    /// (docs/digital-executive-v1-layer-3.md §14, step 4's decided (1)): its boss, named as its
    /// place names them; the ED itself when nobody fills a position above it (FINDINGS A-550:
    /// someone in the structure closes every decision); whoever is at the top of the structure
    /// when it holds no position, and the ED itself when nobody is there (FINDINGS A-551).
    pub fn beyond_capability_limits(&self, ed: &str) -> String {
        let place = self.place(ed);
        if place.held.is_empty() {
            let top = self.filled_top(ed);
            if top.is_empty() {
                return "nobody is at the top of your legal entity to approve: you decide."
                    .to_string();
            }
            return format!(
                "whoever is at the top of your legal entity approves, since you hold no \
                 position: {}. Ask them (case_write by their name), and tell the person it is \
                 being decided.",
                self.people_at(&top)
            );
        }
        if place.bosses.is_empty() {
            return "nobody fills a position above yours to approve: you decide.".to_string();
        }
        let bosses = self.people_at(&place.bosses);
        format!(
            "your boss approves: {bosses}. Ask them (case_write by their name), and tell the \
             person it is being decided."
        )
    }

    /// What the writer `writer` of a message is to the ED `ed`, from the structure: its boss, above
    /// it in its chain, someone it is the boss of, a member or an ED of the legal entity with their
    /// positions, or a contact. None for the ED itself, and for a writer who is no person (a node),
    /// whom `is_person` tells. Whether a holder is an ED, the structure's people tell.
    pub fn writer_relation(&self, ed: &str, writer: &str, is_person: bool) -> Option<String> {
        if writer.trim().is_empty() || writer.eq_ignore_ascii_case(ed) {
            return None;
        }
        let place = self.place(ed);
        let theirs = self.held_by(writer);
        let names = |list: &[usize]| {
            list.iter()
                .map(|&index| self.positions[index].name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let among = |list: &[usize]| {
            list.iter()
                .copied()
                .filter(|index| theirs.contains(index))
                .collect::<Vec<_>>()
        };
        let writer_is_ed = self
            .people
            .get(&key(writer))
            .is_some_and(|person| person.is_ed);
        let an_ed = if writer_is_ed { ", an ED" } else { "" };
        let bosses = among(&place.bosses);
        if !bosses.is_empty() {
            return Some(format!("your boss ({}){an_ed}", names(&bosses)));
        }
        let chain = among(&place.chain);
        if !chain.is_empty() {
            return Some(format!(
                "above you in your chain ({}){an_ed}",
                names(&chain)
            ));
        }
        let reports = among(&place.reports);
        if !reports.is_empty() {
            return Some(format!(
                "someone you are the boss of ({}){an_ed}",
                names(&reports)
            ));
        }
        if !theirs.is_empty() {
            let kind = if writer_is_ed { "an ED" } else { "a member" };
            return Some(format!("{kind} of {} ({})", self.name, names(&theirs)));
        }
        is_person.then(|| format!("a contact, not in the structure of {}", self.name))
    }

    /// The position `index` as `org_chart` gives it: never its limits nor its approvers.
    fn public_position(&self, index: usize) -> Value {
        let position = &self.positions[index];
        let mut out = Map::new();
        out.insert("id".to_string(), json!(position.id));
        out.insert("name".to_string(), json!(position.name));
        out.insert(
            "reports_to".to_string(),
            match self.above(index) {
                Some(up) => json!({"id": self.positions[up].id, "name": self.positions[up].name}),
                None => Value::Null,
            },
        );
        match (self.holder(index), position.holder.as_ref()) {
            (Some(holder), Some(named)) => {
                let mut person = Map::new();
                person.insert("name".to_string(), json!(holder.label()));
                person.insert(
                    "kind".to_string(),
                    json!(if holder.is_ed { "ED" } else { "person" }),
                );
                let allows = |channel: &str| {
                    named
                        .contact_channels
                        .iter()
                        .any(|allowed| allowed.eq_ignore_ascii_case(channel))
                };
                if allows("email") && !holder.emails.is_empty() {
                    person.insert("email".to_string(), json!(holder.emails));
                }
                if allows("phone") && !holder.phones.is_empty() {
                    person.insert("phone".to_string(), json!(holder.phones));
                }
                out.insert("holder".to_string(), Value::Object(person));
            }
            _ => {
                out.insert("holder".to_string(), Value::Null);
                let goes = self.filled_above(index, None).first().copied();
                out.insert(
                    "vacant_goes_to".to_string(),
                    match goes {
                        Some(up) => json!({
                            "position": self.positions[up].id,
                            "name": self.holder(up).map(Person::label),
                        }),
                        None => Value::Null,
                    },
                );
            }
        }
        out.insert(
            "responsibilities".to_string(),
            Value::Array(
                position
                    .responsibilities
                    .iter()
                    .map(|responsibility| json!({"id": responsibility.id, "text": responsibility.text}))
                    .collect(),
            ),
        );
        Value::Object(out)
    }

    /// Whether the position `index` matches `words` (folded, `QUERY_WORD_MIN_CHARS` or longer): any
    /// word of its name, id, responsibilities or holder's name that starts with one of them, or
    /// that one of them starts with.
    fn matches(&self, index: usize, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let position = &self.positions[index];
        let mut text = format!("{} {}", position.name, position.id);
        for responsibility in &position.responsibilities {
            text.push(' ');
            text.push_str(&responsibility.id);
            text.push(' ');
            text.push_str(&responsibility.text);
        }
        if let Some(holder) = self.holder(index) {
            text.push(' ');
            text.push_str(&holder.label());
        }
        let haystack = words_of(&text);
        words.iter().any(|word| {
            haystack.iter().any(|seen| {
                seen.starts_with(word.as_str())
                    || (seen.chars().count() >= 4 && word.starts_with(seen.as_str()))
            })
        })
    }

    /// `org_chart`'s answer: the positions that match `query` (every one without it), from after
    /// the position `cursor` names, within `ORG_CHART_PAGE_MAX_BYTES`.
    pub fn search(&self, query: Option<&str>, cursor: Option<&str>) -> Value {
        let words: Vec<String> = query
            .map(words_of)
            .unwrap_or_default()
            .into_iter()
            .filter(|word| word.chars().count() >= QUERY_WORD_MIN_CHARS)
            .collect();
        let matched: Vec<usize> = (0..self.positions.len())
            .filter(|&index| self.matches(index, &words))
            .collect();
        let from = cursor.map(str::trim).filter(|cursor| !cursor.is_empty());
        let mut page = Vec::new();
        let mut bytes = 0;
        let mut next_cursor = None;
        for &index in matched
            .iter()
            .filter(|&&index| from.is_none_or(|from| self.positions[index].id.as_str() > from))
        {
            let entry = self.public_position(index);
            let size = entry.to_string().len() + 1;
            if !page.is_empty() && bytes + size > ORG_CHART_PAGE_MAX_BYTES {
                next_cursor = page.last().and_then(|last: &Value| last.get("id").cloned());
                break;
            }
            bytes += size;
            page.push(entry);
        }
        let mut answer = json!({
            "status": "ok",
            "legal_entity": self.name,
            "total": self.positions.len(),
            "matched": matched.len(),
            "positions": page,
        });
        if let Some(next) = next_cursor {
            answer["next_cursor"] = next;
        }
        answer
    }
}

/// What an ED reads next to its boss, whoever that is (FINDINGS A-550): leaving an exchange
/// unanswered ends the exchange, never the matter it was about.
const STOPPING_CLOSES_NOTHING: &str = "Stopping an exchange does not close a matter.";

/// What an ED with a boss reads of what is its own (FINDINGS A-554, the operator 2026-12-27: *"la
/// ED decide lo suyo dentro de sus límites"*), in the words the capabilities' block has for a
/// capability's responsibilities. What passes its limits, and what it cannot move, go up: the
/// sentences around it say so.
const WITHIN_LIMITS_YOU_DECIDE: &str = "What falls in your responsibilities and within their \
    limits, you decide alone, with what you have.";

/// Who approves beyond a capability's limits in a tenant with no legal entity: nobody is above
/// the ED there, so it decides (FINDINGS A-551; Fluxbee Cloud validates that an ED has a legal
/// entity, and this is what is read if one has none). It names no legal entity: an ED there reads
/// of none anywhere else.
const BEYOND_WITH_NO_LEGAL_ENTITY: &str = "nobody is above you to approve: you decide.";

/// `lines`, joined, within `PLACE_PROMPT_MAX_BYTES`: the lines past it are left out, with one that
/// says so.
fn bounded(lines: Vec<String>) -> String {
    const LEFT_OUT: &str =
        "[The rest of your place is left out here: org_chart reads your positions.]";
    let mut block = String::new();
    for line in &lines {
        if block.len() + line.len() + 1 + LEFT_OUT.len() + 1 > PLACE_PROMPT_MAX_BYTES {
            block.push('\n');
            block.push_str(LEFT_OUT);
            return block.trim_start().to_string();
        }
        block.push('\n');
        block.push_str(line);
    }
    block.trim_start().to_string()
}

/// A text on one line, its runs of whitespace one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of `text`, in lower case and with their accents taken off, as a query matches them.
fn words_of(text: &str) -> Vec<String> {
    let folded: String = text
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// What reading the structure gave.
#[derive(Debug, Clone, PartialEq)]
pub enum OrgChartRead {
    /// The node's tenant has no legal entity: its EDs work as before layer 3.
    NoLegalEntity,
    /// Identity names a structure whose file has not reached this hive yet, and none was read
    /// before.
    NotOnThisHiveYet,
    Read(Box<OrgChart>),
}

impl OrgChartRead {
    /// Who approves beyond the limits of a capability's responsibilities, for the ED `ed`, by
    /// what reading the structure gave: as its place says; the ED itself in a tenant with no
    /// legal entity, where nobody is above it (FINDINGS A-551); none while the structure
    /// identity names has not reached this hive, where a boss exists and is not read.
    pub fn beyond_capability_limits(&self, ed: &str) -> Option<String> {
        match self {
            Self::Read(chart) => Some(chart.beyond_capability_limits(ed)),
            Self::NoLegalEntity => Some(BEYOND_WITH_NO_LEGAL_ENTITY.to_string()),
            Self::NotOnThisHiveYet => None,
        }
    }
}

/// Reads the identity SHM of the node's hive: its active ILKs, and its directory, which holds each
/// ILK's identifiers.
pub type IlksRead = Arc<dyn Fn() -> std::result::Result<IdentityIlkSnapshot, String> + Send + Sync>;
pub type DirectoryRead =
    Arc<dyn Fn() -> std::result::Result<IdentityDirectory, String> + Send + Sync>;

/// Where an ED's conscious reads its legal entity's structure: the people folder of its hive, and
/// its identity SHM. It keeps the last document read, by its hash.
pub struct OrgChartSource {
    people_dir: PathBuf,
    tenant: Option<String>,
    ilks: IlksRead,
    directory: DirectoryRead,
    kept: Mutex<Option<(String, LegalEntityDocument)>>,
}

impl OrgChartSource {
    /// The source of the node `node_name` (`AI.ed4qm7k2xa@worker1`) of `tenant`, whose people
    /// folder is `people_dir` (`<blob_root>/people`).
    pub fn for_node(node_name: &str, tenant: Option<String>, people_dir: PathBuf) -> Self {
        let hive = node_name
            .rsplit_once('@')
            .map(|(_, hive)| hive.trim().to_string())
            .unwrap_or_default();
        let ilks_hive = hive.clone();
        Self::new(
            people_dir,
            tenant,
            Arc::new(move || {
                list_ilks_from_hive_id(&ilks_hive).map_err(|err| {
                    format!("the identity SHM of hive {ilks_hive} cannot be read: {err}")
                })
            }),
            Arc::new(move || {
                read_identity_directory_from_hive_id(&hive)
                    .map_err(|err| format!("the identity SHM of hive {hive} cannot be read: {err}"))
            }),
        )
    }

    pub fn new(
        people_dir: PathBuf,
        tenant: Option<String>,
        ilks: IlksRead,
        directory: DirectoryRead,
    ) -> Self {
        Self {
            people_dir,
            tenant: tenant
                .map(|tenant| tenant.trim().to_string())
                .filter(|tenant| !tenant.is_empty()),
            ilks,
            directory,
            kept: Mutex::default(),
        }
    }

    /// The active ILKs of the node's hive, as identity's SHM has them now.
    pub fn ilks(&self) -> std::result::Result<Vec<IdentityIlkOption>, String> {
        (self.ilks)().map(|snapshot| snapshot.ilks)
    }

    /// Whether identity says now that the ILK `ilk` is a Digital Executive: a person's record
    /// marked virtual, of any tenant, with a position in a legal entity or with none. Anyone else
    /// is not: a person, a machine, an ILK identity does not hold.
    pub fn is_digital_executive(&self, ilk: &str) -> std::result::Result<bool, String> {
        let wanted = key(ilk);
        Ok(self.ilks()?.iter().any(|held| {
            held.is_virtual && held.ilk_type.trim() == "human" && key(&held.ilk_id) == wanted
        }))
    }

    /// The structure as identity names it now, with its people. A file not on this hive yet, or
    /// whose bytes are not the ones its name says, leaves the last one read in force.
    pub fn read(&self) -> std::result::Result<OrgChartRead, String> {
        let Some(tenant) = self.tenant.as_deref() else {
            return Ok(OrgChartRead::NoLegalEntity);
        };
        let snapshot = (self.ilks)()?;
        let entity_id = legal_entity_ilk_id(tenant);
        let Some(entity) = snapshot.ilks.iter().find(|ilk| {
            ilk.ilk_id.eq_ignore_ascii_case(&entity_id) && ilk.ilk_type.trim() == LEGAL_ENTITY_TYPE
        }) else {
            return Ok(OrgChartRead::NoLegalEntity);
        };
        let Some(hash16) = entity
            .document_hash
            .as_deref()
            .map(|hash| hash.trim().to_ascii_lowercase())
        else {
            return Ok(OrgChartRead::NoLegalEntity);
        };
        let document = self.document(&entity_id, &hash16);
        let Some(document) = document else {
            return Ok(OrgChartRead::NotOnThisHiveYet);
        };
        let directory = (self.directory)()?;
        Ok(OrgChartRead::Read(Box::new(OrgChart::new(
            document,
            &snapshot.ilks,
            &directory,
            tenant,
        ))))
    }

    /// The document named `hash16`: the one kept when it is that one, else its file, kept once read.
    /// The one kept before, while the file cannot be read.
    fn document(&self, entity_id: &str, hash16: &str) -> Option<LegalEntityDocument> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((hash, document)) = kept.as_ref() {
            if hash == hash16 {
                return Some(document.clone());
            }
        }
        let uuid = entity_id
            .trim()
            .strip_prefix("ilk:")
            .unwrap_or(entity_id)
            .to_ascii_lowercase();
        let file = format!("legal-{uuid}_{hash16}.json");
        match read_legal_entity_file(&self.people_dir.join(&file), hash16) {
            Ok(document) => {
                *kept = Some((hash16.to_string(), document.clone()));
                Some(document)
            }
            Err(reason) => {
                tracing::debug!(
                    file = %file,
                    reason = %reason,
                    "the legal entity's structure is not readable on this hive yet: the last one read stays"
                );
                kept.as_ref().map(|(_, document)| document.clone())
            }
        }
    }
}

/// A legal entity's file, at most `LEGAL_ENTITY_DOCUMENT_MAX_BYTES`, whose SHA-256 starts with
/// `hash16`.
fn read_legal_entity_file(
    path: &std::path::Path,
    hash16: &str,
) -> std::result::Result<LegalEntityDocument, String> {
    let file = std::fs::File::open(path).map_err(|err| format!("cannot be opened: {err}"))?;
    let mut bytes = Vec::new();
    file.take(LEGAL_ENTITY_DOCUMENT_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("cannot be read: {err}"))?;
    if bytes.len() as u64 > LEGAL_ENTITY_DOCUMENT_MAX_BYTES {
        return Err("is past its bound of 1 MiB".to_string());
    }
    let digest = Sha256::digest(&bytes);
    let hex: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if hex != hash16 {
        return Err("its bytes are not the ones its name says".to_string());
    }
    serde_json::from_slice(&bytes).map_err(|err| format!("is not a legal entity's document: {err}"))
}

/// `org_chart` for one turn of an ED's conscious.
pub struct OrgChartTool {
    source: Arc<OrgChartSource>,
}

impl OrgChartTool {
    pub fn new(source: Arc<OrgChartSource>) -> Self {
        Self { source }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrgChartArgs {
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    cursor: Option<String>,
}

#[async_trait]
impl AgentTool for OrgChartTool {
    fn card() -> ToolCard {
        ToolCard {
            name: ORG_CHART_TOOL.to_string(),
            summary: "Who handles what in your legal entity: its positions, their \
                responsibilities and who fills each."
                .to_string(),
            when_to_use: "When something is not yours, to find whose it is; when anyone asks who \
                handles what: the structure is public. Without query, every position."
                .to_string(),
            limits: [
                "Never another position's limits or approvers: yours are in your turn.",
                "A holder's email and phone only when the structure allows giving them.",
            ]
            .map(String::from)
            .into(),
            present_when: "the agent's config names the person it speaks as (`speaks_as`), a \
                Digital Executive's conscious"
                .to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "maxLength": QUERY_MAX_CHARS,
                        "description": "Words of the matter or of a name; a position matches \
                            any of them."
                    },
                    "cursor": {
                        "type": "string",
                        "description": "The next_cursor of an earlier answer."
                    }
                },
                "additionalProperties": false
            }),
            output: json!({
                "description": "`{status: \"ok\", legal_entity, total, matched, positions, \
                    next_cursor?}`: each position with its id, name, reports_to, holder \
                    ({name, kind, email?, phone?} or null with vacant_goes_to) and \
                    responsibilities ({id, text}).",
                "type": "object",
                "properties": {
                    "status": { "const": "ok" },
                    "legal_entity": { "type": "string" },
                    "total": { "type": "integer" },
                    "matched": { "type": "integer" },
                    "positions": { "type": "array" },
                    "next_cursor": { "type": "string" }
                },
                "required": ["status", "legal_entity", "total", "matched", "positions"]
            }),
            errors: vec![
                ToolErrorCode::new(
                    NO_LEGAL_ENTITY,
                    "Your tenant has no legal entity: there is no structure to read.",
                ),
                ToolErrorCode::new(
                    NOT_ON_THIS_HIVE_YET,
                    "The structure has not reached this hive yet: ask again in a few seconds.",
                ),
            ],
        }
    }

    async fn call(&self, arguments: Value) -> Result<Value> {
        let invalid =
            |problem: String| AiSdkError::Protocol(format!("{ORG_CHART_TOOL}: {problem}"));
        let args: OrgChartArgs = serde_json::from_value(arguments).map_err(|err| {
            invalid(format!(
                "invalid arguments (expected {{query?, cursor?}}): {err}"
            ))
        })?;
        let query = args
            .query
            .as_deref()
            .map(|query| query.chars().take(QUERY_MAX_CHARS).collect::<String>());
        let refused = |code: &str, message: &str, retryable: bool| {
            json!({
                "status": "error",
                "error_code": code,
                "message": format!("{ORG_CHART_TOOL}: {message}"),
                "retryable": retryable
            })
        };
        match self.source.read() {
            Ok(OrgChartRead::Read(chart)) => {
                Ok(chart.search(query.as_deref(), args.cursor.as_deref()))
            }
            Ok(OrgChartRead::NoLegalEntity) => Ok(refused(
                NO_LEGAL_ENTITY,
                "your tenant has no legal entity: there is no structure to read",
                false,
            )),
            Ok(OrgChartRead::NotOnThisHiveYet) => Ok(refused(
                NOT_ON_THIS_HIVE_YET,
                "the structure has not reached this hive yet: ask again in a few seconds",
                true,
            )),
            Err(reason) => {
                tracing::warn!(reason = %reason, "org_chart: identity could not be read");
                Ok(refused(
                    NOT_ON_THIS_HIVE_YET,
                    "identity could not be read on this hive now: ask again in a few seconds",
                    true,
                ))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use fluxbee_sdk::identity::{
        PersonIdentifier, IDENTIFIER_SOURCE_EDIT, IDENTIFIER_SOURCE_IO,
        IDENTIFIER_SOURCE_REGISTRATION,
    };

    use super::*;

    const TENANT: &str = "tnt:77f601f7-c045-44dc-bb97-5aab22b067a4";
    const MARTA: &str = "ilk:00000000-0000-4000-8000-000000000001";
    const DIEGO: &str = "ilk:00000000-0000-4000-8000-000000000002";
    pub(crate) const CARLOS: &str = "ilk:00000000-0000-4000-8000-000000000003";
    pub(crate) const LAURA: &str = "ilk:00000000-0000-4000-8000-000000000004";
    pub(crate) const TEMPORAL: &str = "ilk:00000000-0000-4000-8000-000000000005";
    /// Laura Sur's conscious, as identity's SHM has its agent ILK.
    pub(crate) const LAURA_NODE: &str = "AI.laurasur@worker1";
    pub(crate) const PEDRO: &str = "ilk:00000000-0000-4000-8000-000000000006";
    const GONE: &str = "ilk:00000000-0000-4000-8000-000000000007";
    const CLIENT: &str = "ilk:00000000-0000-4000-8000-000000000008";

    fn ilk(id: &str, name: &str, virtual_person: bool) -> IdentityIlkOption {
        serde_json::from_value(json!({
            "ilk_id": id, "tenant_id": TENANT, "display_name": name, "handler_node": null,
            "registration_status": "complete", "ilk_type": "human", "virtual": virtual_person,
        }))
        .unwrap()
    }

    /// One more identifier of the person `ilk` in `directory`, written by `source` after the ones
    /// they hold.
    fn hold(
        directory: &mut IdentityDirectory,
        ilk: &str,
        id_type: &str,
        identifier: &str,
        scope: &str,
        source: &str,
    ) {
        let held = directory.identifiers.entry(key(ilk)).or_default();
        let written_at_ms = held.len() as u64 + 1;
        held.push(PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: scope.to_string(),
            source: source.to_string(),
            written_at_ms,
        });
    }

    /// The people, and their identifiers as their registrations wrote them: a person's Fluxbee
    /// Cloud account's email and an ED's own address, the installation's; a person's phones, the
    /// tenant's.
    fn people() -> (Vec<IdentityIlkOption>, IdentityDirectory) {
        let ilks = vec![
            ilk(MARTA, "Marta Ruiz", false),
            ilk(DIEGO, "Diego Paz", false),
            ilk(CARLOS, "Carlos Medina", false),
            ilk(LAURA, "Laura Sur", true),
            ilk(TEMPORAL, "Temporal", true),
            ilk(PEDRO, "Pedro Prueba", true),
            ilk(CLIENT, "Ana Cliente", false),
        ];
        let mut directory = IdentityDirectory {
            ilks: ilks.clone(),
            ..IdentityDirectory::default()
        };
        for (whose, id_type, identifier, scope) in [
            (MARTA, EMAIL_TYPE, "marta@lab.test", INSTALLATION_SCOPE),
            (DIEGO, EMAIL_TYPE, "diego@lab.test", INSTALLATION_SCOPE),
            (DIEGO, PHONE_IDENTIFIER_TYPE, "+541155550102", TENANT),
            (DIEGO, PHONE_IDENTIFIER_TYPE, "+541155550103", TENANT),
            (CARLOS, EMAIL_TYPE, "carlos@lab.test", INSTALLATION_SCOPE),
            (CARLOS, PHONE_IDENTIFIER_TYPE, "+541155550101", TENANT),
            (LAURA, EMAIL_TYPE, "laura@ed.example", INSTALLATION_SCOPE),
        ] {
            hold(
                &mut directory,
                whose,
                id_type,
                identifier,
                scope,
                IDENTIFIER_SOURCE_REGISTRATION,
            );
        }
        (ilks, directory)
    }

    fn document() -> LegalEntityDocument {
        serde_json::from_value(document_json()).unwrap()
    }

    fn document_json() -> Value {
        json!({
            "schema": 1,
            "name": "Papeles del Sur S.A.",
            "positions": [
                {"id": "administracion", "name": "Administración", "reports_to": "direccion",
                 "holder": {"ilk": GONE, "contact_channels": ["email"]},
                 "responsibilities": [{"id": "pagos", "text": "Pagos y cobranzas", "limits": "", "approver": null}]},
                {"id": "asistente-administracion", "name": "Asistente de administración",
                 "reports_to": "administracion", "holder": {"ilk": TEMPORAL, "contact_channels": []},
                 "responsibilities": [{"id": "facturas", "text": "Facturas", "limits": "Ninguna sin orden", "approver": null}]},
                {"id": "asistente-ventas", "name": "Asistente de ventas", "reports_to": "ventas",
                 "holder": {"ilk": LAURA, "contact_channels": ["email"]},
                 "responsibilities": [
                     {"id": "cotizaciones", "text": "Clientes, cotizaciones y pedidos",
                      "limits": "Descuentos hasta 5%", "approver": null},
                     {"id": "reclamos", "text": "Reclamos de clientes", "limits": null, "approver": "direccion"}]},
                {"id": "compras", "name": "Compras", "reports_to": "direccion",
                 "holder": {"ilk": CARLOS, "contact_channels": ["email", "phone"]},
                 "responsibilities": [{"id": "entregas", "text": "Entregas y remitos", "limits": "Secreto de compras", "approver": null}]},
                {"id": "direccion", "name": "Dirección", "reports_to": null,
                 "holder": {"ilk": MARTA, "contact_channels": ["email"]},
                 "responsibilities": [{"id": "rumbo", "text": "Dirección general", "limits": "", "approver": null}]},
                {"id": "ventas", "name": "Ventas", "reports_to": "direccion",
                 "holder": {"ilk": DIEGO, "contact_channels": ["email"]},
                 "responsibilities": [{"id": "precios", "text": "Precios y descuentos", "limits": "Hasta 15%", "approver": null}]}
            ]
        })
    }

    /// The structure of Papeles del Sur S.A. as a node of its tenant reads it, its file in a folder
    /// of its own, with Laura Sur's conscious on `LAURA_NODE` (docs/digital-executive-v1-layer-3.md,
    /// step 3).
    pub(crate) fn papeles_source() -> Arc<OrgChartSource> {
        let dir = std::env::temp_dir().join(format!("org-chart-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hash = write_document(&dir, &document_json());
        let (mut ilks, directory) = people();
        let mut entity: IdentityIlkOption = serde_json::from_value(json!({
            "ilk_id": legal_entity_ilk_id(TENANT), "tenant_id": TENANT, "display_name": "Papeles del Sur S.A.",
            "handler_node": null, "registration_status": "complete", "ilk_type": "legal_entity",
        }))
        .unwrap();
        entity.document_hash = Some(hash);
        ilks.push(entity);
        ilks.push(
            serde_json::from_value(json!({
                "ilk_id": "ilk:00000000-0000-4000-8000-0000000000a4", "tenant_id": TENANT,
                "display_name": "Laura Sur", "handler_node": LAURA_NODE,
                "registration_status": "complete", "ilk_type": "agent",
                "work_role": "conscious", "works_for": LAURA,
            }))
            .unwrap(),
        );
        let snapshot = IdentityIlkSnapshot { seq: 1, ilks };
        Arc::new(OrgChartSource::new(
            dir,
            Some(TENANT.to_string()),
            Arc::new(move || Ok(snapshot.clone())),
            Arc::new(move || Ok(directory.clone())),
        ))
    }

    fn chart() -> OrgChart {
        let (ilks, directory) = people();
        OrgChart::new(document(), &ilks, &directory, TENANT)
    }

    #[test]
    fn a_placed_ed_reads_its_place_with_its_limits_and_who_approves() {
        let block = chart().place_block(LAURA);
        assert!(
            block.starts_with("Your place:\nYou are Laura Sur, of Papeles del Sur S.A."),
            "{block}"
        );
        assert!(block.contains(
            "Your position: Asistente de ventas (asistente-ventas), under Ventas (ventas)."
        ));
        assert!(block.contains("- cotizaciones: Clientes, cotizaciones y pedidos"));
        assert!(block.contains(
            "Your limits: Descuentos hasta 5%. Beyond them, Diego Paz (Ventas) approves."
        ));
        assert!(block
            .contains("Your limits: none stated. Beyond them, Marta Ruiz (Dirección) approves."));
        assert!(block.contains(
            "Your boss: Diego Paz (Ventas). What falls in your responsibilities and within \
             their limits, you decide alone, with what you have."
        ));
        assert!(block.contains("Above in your chain: Marta Ruiz (Dirección)."));
        assert!(block.contains("You are the boss of: nobody."));
        // Never another position's limits.
        assert!(!block.contains("Hasta 15%") && !block.contains("Secreto de compras"));
    }

    #[test]
    fn a_holder_gone_leaves_a_vacant_position_whose_problems_go_up() {
        let chart = chart();
        // The assistant's boss is the nearest filled position above: Administración's holder is
        // gone, so Marta.
        let block = chart.place_block(TEMPORAL);
        assert!(
            block.contains("Your boss: Marta Ruiz (Dirección)."),
            "{block}"
        );
        assert!(
            block.contains(
                "Beyond them, Administración approves, vacant now: Marta Ruiz (Dirección) decides."
            ),
            "{block}"
        );
        let vacant = chart.search(Some("pagos"), None);
        assert_eq!(vacant["matched"], 1);
        let position = &vacant["positions"][0];
        assert_eq!(position["holder"], Value::Null);
        assert_eq!(
            position["vacant_goes_to"],
            json!({"position": "direccion", "name": "Marta Ruiz"})
        );
        // Marta is the boss of Diego, Carlos and the assistant whose boss position is vacant.
        let marta = chart.place_block(MARTA);
        assert!(
            marta.contains(
                "Your boss: nobody fills a position above yours. What reaches you, you decide. \
                 Stopping an exchange does not close a matter."
            ),
            "{marta}"
        );
        // Past the vacant position, the matter the assistant cannot move goes up to Marta; what
        // is its own within its limits it decides alone (FINDINGS A-554).
        assert!(
            block.contains(
                "Your boss: Marta Ruiz (Dirección). What falls in your responsibilities and \
                 within their limits, you decide alone, with what you have. A matter of yours \
                 that you cannot move forward goes up to your boss, who decides (case_write by \
                 their name). Stopping an exchange does not close a matter."
            ),
            "{block}"
        );
        // Whoever has nobody above reads no such sentence: what reaches it, it decides.
        assert!(!marta.contains("you decide alone"), "{marta}");
        assert!(marta.contains(
            "You are the boss of: Temporal (Asistente de administración), Carlos Medina (Compras), Diego Paz (Ventas)."
        ), "{marta}");
    }

    /// Step 4: beyond a capability's limits the ED's boss approves, named as its place names them;
    /// with nobody filled above it the ED decides (FINDINGS A-550); with no position, whoever is
    /// at the top of the structure, and the ED itself with nobody there (FINDINGS A-551).
    #[test]
    fn beyond_a_capabilitys_limits_the_boss_approves() {
        let chart = chart();
        assert_eq!(
            chart.beyond_capability_limits(LAURA),
            "your boss approves: Diego Paz (Ventas). Ask them (case_write by their name), and tell \
             the person it is being decided."
        );
        assert_eq!(
            chart.beyond_capability_limits(MARTA),
            "nobody fills a position above yours to approve: you decide."
        );
        assert_eq!(
            chart.beyond_capability_limits(PEDRO),
            "whoever is at the top of your legal entity approves, since you hold no position: \
             Marta Ruiz (Dirección). Ask them (case_write by their name), and tell the person it \
             is being decided."
        );
        // No text an ED reads ends in "you cannot decide it".
        for ed in [LAURA, MARTA, PEDRO, TEMPORAL] {
            assert!(!chart.beyond_capability_limits(ed).contains("cannot"));
            assert!(!chart.place_block(ed).contains("cannot decide"));
        }
    }

    /// FINDINGS A-551: by what reading the structure gave. In a tenant with no legal entity
    /// nobody is above the ED, so it decides; a structure that has not reached this hive says
    /// nothing, and the capabilities' block keeps its own words for a boss it cannot name.
    #[test]
    fn beyond_a_capabilitys_limits_by_what_the_structure_read_gave() {
        assert_eq!(
            OrgChartRead::NoLegalEntity.beyond_capability_limits(PEDRO),
            Some("nobody is above you to approve: you decide.".to_string())
        );
        assert_eq!(
            OrgChartRead::NotOnThisHiveYet.beyond_capability_limits(PEDRO),
            None
        );
        assert_eq!(
            OrgChartRead::Read(Box::new(chart())).beyond_capability_limits(LAURA),
            Some(chart().beyond_capability_limits(LAURA))
        );
    }

    /// FINDINGS A-551: with nobody filling the top, an ED with no position decides.
    #[test]
    fn an_ed_with_no_position_and_nobody_at_the_top_decides() {
        let (ilks, directory) = people();
        let ilks: Vec<IdentityIlkOption> = ilks
            .into_iter()
            .filter(|ilk| !ilk.ilk_id.eq_ignore_ascii_case(MARTA))
            .collect();
        let chart = OrgChart::new(document(), &ilks, &directory, TENANT);
        assert_eq!(
            chart.beyond_capability_limits(PEDRO),
            "nobody is at the top of your legal entity to approve: you decide."
        );
        assert!(
            chart
                .place_block(PEDRO)
                .contains("Nobody fills its top: a decision beyond your limits, you take."),
            "{}",
            chart.place_block(PEDRO)
        );
    }

    #[test]
    fn an_ed_with_no_position_is_told_so() {
        let block = chart().place_block(PEDRO);
        assert_eq!(
            block,
            "Your place:\nYou are Pedro Prueba, and you hold no position in Papeles del Sur S.A., your \
             legal entity: you have no boss and no responsibilities of your own. A decision beyond \
             your limits is taken by whoever is at its top, Marta Ruiz (Dirección): ask them \
             (case_write by their name) and tell the person it is being decided. Its structure is \
             public: org_chart says who handles what, and you may tell anyone who asks."
        );
    }

    #[test]
    fn the_writer_is_named_by_what_they_are_to_the_ed() {
        let chart = chart();
        let relation = |writer: &str, person: bool| chart.writer_relation(LAURA, writer, person);
        assert_eq!(relation(DIEGO, true).as_deref(), Some("your boss (Ventas)"));
        assert_eq!(
            relation(MARTA, true).as_deref(),
            Some("above you in your chain (Dirección)")
        );
        assert_eq!(
            relation(CARLOS, true).as_deref(),
            Some("a member of Papeles del Sur S.A. (Compras)")
        );
        assert_eq!(
            relation(TEMPORAL, true).as_deref(),
            Some("an ED of Papeles del Sur S.A. (Asistente de administración)")
        );
        assert_eq!(
            relation(CLIENT, true).as_deref(),
            Some("a contact, not in the structure of Papeles del Sur S.A.")
        );
        assert_eq!(relation("ilk:wf-node", false), None);
        assert_eq!(relation(LAURA, true), None);
        assert_eq!(
            chart.writer_relation(DIEGO, LAURA, true).as_deref(),
            Some("someone you are the boss of (Asistente de ventas), an ED")
        );
        // An ED with no position still knows a member from a contact.
        assert_eq!(
            chart.writer_relation(PEDRO, DIEGO, true).as_deref(),
            Some("a member of Papeles del Sur S.A. (Ventas)")
        );
    }

    #[test]
    fn org_chart_gives_who_handles_what_and_only_the_channels_allowed() {
        let chart = chart();
        let found = chart.search(Some("¿Quién se ocupa de las ENTREGAS?"), None);
        assert_eq!(found["legal_entity"], "Papeles del Sur S.A.");
        assert_eq!(found["total"], 6);
        assert_eq!(found["matched"], 1);
        assert_eq!(
            found["positions"][0],
            json!({
                "id": "compras", "name": "Compras",
                "reports_to": {"id": "direccion", "name": "Dirección"},
                "holder": {"name": "Carlos Medina", "kind": "person",
                           "email": ["carlos@lab.test"], "phone": ["+541155550101"]},
                "responsibilities": [{"id": "entregas", "text": "Entregas y remitos"}]
            })
        );
        // Diego's phones are his, but his position gives only his email.
        let diego = chart.search(Some("descuento"), None);
        assert_eq!(
            diego["positions"][0]["holder"],
            json!({"name": "Diego Paz", "kind": "person", "email": ["diego@lab.test"]})
        );
        // An ED's own address; nothing of limits or approvers anywhere.
        let all = chart.search(None, None);
        assert_eq!(all["matched"], 6);
        let text = all.to_string();
        assert!(
            !text.contains("limits") && !text.contains("approver") && !text.contains("Hasta 15%")
        );
        let laura = all["positions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|position| position["id"] == "asistente-ventas")
            .unwrap();
        assert_eq!(
            laura["holder"],
            json!({"name": "Laura Sur", "kind": "ED", "email": ["laura@ed.example"]})
        );
        // Short words match nothing alone, and nothing that matches is no error.
        assert_eq!(chart.search(Some("de la"), None)["matched"], 6);
        assert_eq!(chart.search(Some("aeronaves"), None)["matched"], 0);
    }

    #[test]
    fn a_persons_other_emails_follow_their_login_each_once() {
        let (ilks, mut directory) = people();
        // Carlos's other emails (FINDINGS A-503), and his account's email written in the tenant's
        // scope too, as a merged contact leaves it.
        for (address, source) in [
            ("c.medina@gmail.com", IDENTIFIER_SOURCE_EDIT),
            ("carlos@lab.test", IDENTIFIER_SOURCE_IO),
            ("a.carlos@home.example", IDENTIFIER_SOURCE_EDIT),
        ] {
            hold(&mut directory, CARLOS, EMAIL_TYPE, address, TENANT, source);
        }
        // An email of another tenant's scope is not his here.
        hold(
            &mut directory,
            CARLOS,
            EMAIL_TYPE,
            "carlos@other.example",
            "tnt:00000000-0000-4000-8000-0000000000ff",
            IDENTIFIER_SOURCE_IO,
        );
        let chart = OrgChart::new(document(), &ilks, &directory, TENANT);
        let found = chart.search(Some("entregas"), None);
        assert_eq!(
            found["positions"][0]["holder"]["email"],
            json!([
                "carlos@lab.test",
                "a.carlos@home.example",
                "c.medina@gmail.com"
            ])
        );
        // Any of them names him.
        let named = chart.members_named("<C.Medina@gmail.com>");
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].ilk, CARLOS);
    }

    #[test]
    fn org_chart_pages_by_its_bytes_in_the_order_of_the_ids() {
        let (ilks, directory) = people();
        let mut document = document();
        for n in 0..40 {
            document.positions.push(Position {
                id: format!("z-carga-{n:02}"),
                name: format!("Carga {n}"),
                reports_to: Some("direccion".to_string()),
                holder: None,
                responsibilities: vec![Responsibility {
                    id: format!("carga-{n:02}"),
                    text: "x".repeat(400),
                    limits: String::new(),
                    approver: None,
                }],
            });
        }
        let chart = OrgChart::new(document, &ilks, &directory, TENANT);
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = chart.search(None, cursor.as_deref());
            assert!(page["positions"].to_string().len() <= ORG_CHART_PAGE_MAX_BYTES + 1024);
            for position in page["positions"].as_array().unwrap() {
                seen.push(position["id"].as_str().unwrap().to_string());
            }
            match page.get("next_cursor").and_then(Value::as_str) {
                Some(next) => cursor = Some(next.to_string()),
                None => break,
            }
        }
        assert_eq!(seen.len(), 46);
        let mut sorted = seen.clone();
        sorted.sort();
        assert_eq!(seen, sorted);
    }

    #[test]
    fn the_place_block_stays_within_its_bound() {
        let (ilks, directory) = people();
        let mut document = document();
        let laura = document
            .positions
            .iter_mut()
            .find(|position| position.id == "asistente-ventas")
            .unwrap();
        for n in 0..40 {
            laura.responsibilities.push(Responsibility {
                id: format!("extra-{n}"),
                text: "y".repeat(300),
                limits: String::new(),
                approver: None,
            });
        }
        let block = OrgChart::new(document, &ilks, &directory, TENANT).place_block(LAURA);
        assert!(block.len() <= PLACE_PROMPT_MAX_BYTES, "{}", block.len());
        assert!(block.ends_with(
            "[The rest of your place is left out here: org_chart reads your positions.]"
        ));
    }

    fn source_in(dir: &std::path::Path, hash: Option<&str>) -> OrgChartSource {
        let (mut ilks, directory) = people();
        let mut entity: IdentityIlkOption = serde_json::from_value(json!({
            "ilk_id": legal_entity_ilk_id(TENANT), "tenant_id": TENANT, "display_name": "Papeles del Sur S.A.",
            "handler_node": null, "registration_status": "complete", "ilk_type": "legal_entity",
        }))
        .unwrap();
        entity.document_hash = hash.map(str::to_string);
        ilks.push(entity);
        let snapshot = IdentityIlkSnapshot { seq: 1, ilks };
        OrgChartSource::new(
            dir.to_path_buf(),
            Some(TENANT.to_string()),
            Arc::new(move || Ok(snapshot.clone())),
            Arc::new(move || Ok(directory.clone())),
        )
    }

    fn write_document(dir: &std::path::Path, document: &Value) -> String {
        let bytes = serde_json::to_vec(document).unwrap();
        let hash16: String = Sha256::digest(&bytes)
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect();
        let uuid = legal_entity_ilk_id(TENANT)
            .trim_start_matches("ilk:")
            .to_string();
        std::fs::write(dir.join(format!("legal-{uuid}_{hash16}.json")), bytes).unwrap();
        hash16
    }

    /// A Digital Executive is told from a person by identity's record alone, with a position
    /// in the structure or with none, whatever the case of the ILK asked.
    #[test]
    fn the_source_says_whether_an_ilk_is_a_digital_executive() {
        let dir = std::env::temp_dir().join(format!("org-chart-{}", uuid::Uuid::new_v4()));
        let mut ilks = vec![
            ilk(LAURA, "Laura Sur", true),
            ilk(PEDRO, "Pedro Prueba", false),
        ];
        // A machine marked virtual is no Digital Executive.
        let mut machine = ilk(CLIENT, "A workflow", true);
        machine.ilk_type = "agent".to_string();
        ilks.push(machine);
        let snapshot = IdentityIlkSnapshot { seq: 1, ilks };
        let source = OrgChartSource::new(
            dir.clone(),
            None,
            Arc::new(move || Ok(snapshot.clone())),
            Arc::new(|| Ok(IdentityDirectory::default())),
        );
        assert_eq!(source.is_digital_executive(LAURA), Ok(true));
        assert_eq!(
            source.is_digital_executive(&format!(" {} ", LAURA.to_ascii_uppercase())),
            Ok(true)
        );
        assert_eq!(source.is_digital_executive(PEDRO), Ok(false));
        assert_eq!(source.is_digital_executive(CLIENT), Ok(false));
        assert_eq!(source.is_digital_executive(GONE), Ok(false));

        // An identity that cannot be read says so: nothing is guessed.
        let unread = OrgChartSource::new(
            dir,
            None,
            Arc::new(|| Err("no identity here".to_string())),
            Arc::new(|| Ok(IdentityDirectory::default())),
        );
        assert_eq!(
            unread.is_digital_executive(LAURA),
            Err("no identity here".to_string())
        );
    }

    #[test]
    fn the_source_reads_the_file_identity_names_and_keeps_the_last_one() {
        let dir = std::env::temp_dir().join(format!("org-chart-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // No legal entity, or one with no document: no structure.
        let none = OrgChartSource::new(
            dir.clone(),
            Some(TENANT.to_string()),
            Arc::new(|| {
                Ok(IdentityIlkSnapshot {
                    seq: 1,
                    ilks: people().0,
                })
            }),
            Arc::new(|| Ok(people().1)),
        );
        assert_eq!(none.read().unwrap(), OrgChartRead::NoLegalEntity);
        assert_eq!(
            source_in(&dir, None).read().unwrap(),
            OrgChartRead::NoLegalEntity
        );
        // Named, its file not here yet.
        assert_eq!(
            source_in(&dir, Some("0123456789abcdef")).read().unwrap(),
            OrgChartRead::NotOnThisHiveYet
        );
        // Here: read.
        let first = json!({"schema": 1, "name": "Papeles del Sur S.A.", "positions": []});
        let hash = write_document(&dir, &first);
        let source = source_in(&dir, Some(&hash));
        let OrgChartRead::Read(chart) = source.read().unwrap() else {
            panic!("read")
        };
        assert_eq!(chart.name, "Papeles del Sur S.A.");
        // A file whose bytes are not the ones its name says is not read.
        let uuid = legal_entity_ilk_id(TENANT)
            .trim_start_matches("ilk:")
            .to_string();
        std::fs::write(
            dir.join(format!("legal-{uuid}_ffffffffffffffff.json")),
            b"{}",
        )
        .unwrap();
        assert_eq!(
            source_in(&dir, Some("ffffffffffffffff")).read().unwrap(),
            OrgChartRead::NotOnThisHiveYet
        );
        // A new hash whose file has not come keeps the last one read in force.
        let kept = source_in(&dir, Some(&hash));
        assert!(matches!(kept.read().unwrap(), OrgChartRead::Read(_)));
        *kept.kept.lock().unwrap() = Some((hash.clone(), serde_json::from_value(first).unwrap()));
        let moved = OrgChartSource {
            people_dir: dir.clone(),
            tenant: Some(TENANT.to_string()),
            ilks: source_in(&dir, Some("aaaaaaaaaaaaaaaa")).ilks,
            directory: Arc::new(|| Ok(people().1)),
            kept: Mutex::new(kept.kept.lock().unwrap().clone()),
        };
        let OrgChartRead::Read(chart) = moved.read().unwrap() else {
            panic!("the last one read")
        };
        assert_eq!(chart.name, "Papeles del Sur S.A.");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn the_tool_refuses_with_no_legal_entity_and_reads_with_one() {
        let dir = std::env::temp_dir().join(format!("org-chart-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = OrgChartTool::new(Arc::new(source_in(&dir, None)));
        let answer = AgentTool::call(&tool, json!({})).await.unwrap();
        assert_eq!(answer["error_code"], NO_LEGAL_ENTITY);
        let tool = OrgChartTool::new(Arc::new(source_in(&dir, Some("0123456789abcdef"))));
        let answer = AgentTool::call(&tool, json!({"query": "ventas"}))
            .await
            .unwrap();
        assert_eq!(answer["error_code"], NOT_ON_THIS_HIVE_YET);
        assert_eq!(answer["retryable"], true);
        let hash = write_document(&dir, &serde_json::to_value(json!({
            "schema": 1, "name": "Papeles del Sur S.A.",
            "positions": [{"id": "direccion", "name": "Dirección", "reports_to": null,
                           "holder": {"ilk": MARTA, "contact_channels": ["email"]}, "responsibilities": []}]
        })).unwrap());
        let tool = OrgChartTool::new(Arc::new(source_in(&dir, Some(&hash))));
        let answer = AgentTool::call(&tool, json!({})).await.unwrap();
        assert_eq!(answer["status"], "ok");
        assert_eq!(
            answer["positions"][0]["holder"]["email"],
            json!(["marta@lab.test"])
        );
        assert!(AgentTool::call(&tool, json!({"who": "x"})).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
