//! Messages between the EDs of one legal entity (docs/digital-executive-v1-layer-3.md, step 3): a
//! consult, a pass and an answer go from one ED's conscious to the other's, by node name, as a
//! `user` message, never through a channel. Each carries what it is (`meta.context.between_eds`) and
//! the case it is for (`meta.context.case`); its thread is that case's (`thread:case:<ref>`), and its
//! writer is the ED. The receiver takes one only from the conscious of an ED of its legal entity
//! (the AI node's `screen`), and counts it, as the sender counts each it sends: the count of a
//! matter is a fact its model reads (`matter_count_fact`, FINDINGS A-550), and it bounds nothing.

use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use fluxbee_sdk::identity::IdentityIlkOption;
use fluxbee_sdk::protocol::{MemoryTurn, MemoryTurnDirection, MemoryTurnParty};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capabilities::CapabilityConversation;
use crate::cases::{CaseId, CaseRef, CaseReference};
use crate::message::Message;
use crate::org_chart::OrgChart;
use crate::runtime::{notice_kind, COPY_NOTICE};
use crate::speaks_as::SPEAKS_AS_WORK_ROLE;

/// What a message between EDs is, in `meta.context`.
pub const BETWEEN_EDS_KEY: &str = "between_eds";

/// The case a message is for, `{"ref": …, "root": …}`, in `meta.context` (the cases' §4.2).
pub const CASE_KEY: &str = "case";

/// The channel a case names a conversation with another ED by.
pub const INTERNAL_CHANNEL: &str = "internal";

/// The messages between EDs of one matter (a root), sent and taken together, from which an ED's
/// model reads their count (FINDINGS A-550): normal work ends below it. No count bounds a matter.
pub const MATTER_COUNT_SHOWN_FROM: u32 = 6;

/// The turns of a conversation a pass carries: the memory package's last ones, and the message
/// answered.
pub const PASS_TURNS_MAX: usize = 20;

/// A turn's text in a pass, in characters, as the memory package cuts it.
pub const PASS_TURN_TEXT_MAX_CHARS: usize = 2_000;

/// The lines of the case's log a pass carries, its last.
pub const PASS_LOG_LINES: usize = 10;

/// The prefix of a case's thread.
const CASE_THREAD_PREFIX: &str = "thread:case:";

/// What a message between EDs is (§6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BetweenEdsKind {
    /// The sender asks the receiver to resolve something: the problem and its contact stay the
    /// sender's.
    Consult,
    /// The problem goes to the receiver, who owns it now, with its contact.
    Pass,
    /// The answer to a consult, or to anything the other ED sent.
    Answer,
}

impl BetweenEdsKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BetweenEdsKind::Consult => "consult",
            BetweenEdsKind::Pass => "pass",
            BetweenEdsKind::Answer => "answer",
        }
    }
}

/// The contact of a passed case: whom the new owner talks with now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassContact {
    pub ilk: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The medium of the conversation the passing ED had with them, when it had one: `email`.
    /// Where to write to them is no part of a pass: the new owner names them, and its own node
    /// finds their identifier by their ILK (docs/ich-and-identifiers-v1.md §7.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

impl PassContact {
    /// `Juan Perez (email)`: their name, with the medium they talked by when there was one; their
    /// ILK only when the pass brings no name.
    pub fn line(&self) -> String {
        let who = self.name.as_deref().unwrap_or(&self.ilk);
        match &self.channel {
            Some(channel) => format!("{who} ({channel})"),
            None => who.to_string(),
        }
    }
}

/// One turn of the conversation a pass carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassTurn {
    /// Who wrote it.
    pub from: String,
    pub text: String,
    /// When, RFC 3339 UTC; empty when unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
}

/// What a pass carries besides its text (§6: *"the history goes with it"*).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// What the case is about.
    pub what: String,
    /// The case's log, its last lines.
    #[serde(default)]
    pub log: Vec<String>,
    pub contact: PassContact,
    /// The conversation with the contact, oldest first; empty when the pass was made away from it.
    #[serde(default)]
    pub history: Vec<PassTurn>,
}

/// `meta.context.between_eds`: what a message between EDs is, and a pass's own facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BetweenEds {
    pub kind: BetweenEdsKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<Pass>,
}

impl BetweenEds {
    pub fn of(kind: BetweenEdsKind) -> Self {
        Self { kind, pass: None }
    }

    /// Its value in `meta.context`.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// A message between EDs, as its turn holds it: what it is, the case it is for, and the ED that
/// sent it (its `src_ilk`, which the screen checked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BetweenEdsTurn {
    pub between: BetweenEds,
    pub case: CaseReference,
    pub from_ed: String,
}

/// The copies a turn's messages carry in a conversation (docs/digital-executive-v1-layer-3.md, step
/// 3): after a pass, what goes to its contact in their conversation in the same turn, the turn's
/// answer or a `case_tell`, carries the new owner in copy (`meta.context.io.cc`), on mail. A copy
/// names a person by ILK, and the IO node finds their address (docs/ich-and-identifiers-v1.md §7.2).
#[derive(Debug, Default)]
pub struct TurnCopies {
    copies: Mutex<Vec<(String, String)>>,
}

impl TurnCopies {
    /// From now on in this turn, what goes in `thread` is copied to the person `ilk`.
    pub fn add(&self, thread: &str, ilk: &str) {
        let mut copies = self.copies.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = (thread.to_string(), ilk.trim().to_ascii_lowercase());
        if !copies.contains(&entry) {
            copies.push(entry);
        }
    }

    /// The people, by ILK, what goes in `thread` is copied to.
    pub fn of_thread(&self, thread: &str) -> Vec<String> {
        self.copies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(of, _)| of == thread)
            .map(|(_, ilk)| ilk.clone())
            .collect()
    }
}

/// Whether `msg` says it is a message between EDs: a `user` message with `meta.context.between_eds`,
/// whatever its shape. The screen drops one it does not take.
pub fn says_between_eds(msg: &Message) -> bool {
    msg.meta.msg_type.eq_ignore_ascii_case("user")
        && msg
            .meta
            .context
            .as_ref()
            .and_then(|context| context.get(BETWEEN_EDS_KEY))
            .is_some_and(|value| !value.is_null())
}

/// The message between EDs `msg` is: its `between_eds` and its `case` as they must be, and its
/// sender's `src_ilk`. None for any other message, and for one of another shape.
pub fn between_eds_of(msg: &Message) -> Option<BetweenEdsTurn> {
    if !says_between_eds(msg) {
        return None;
    }
    let context = msg.meta.context.as_ref()?;
    let between: BetweenEds = serde_json::from_value(context.get(BETWEEN_EDS_KEY)?.clone()).ok()?;
    let case: CaseReference = serde_json::from_value(context.get(CASE_KEY)?.clone()).ok()?;
    let from_ed = msg
        .meta
        .src_ilk
        .as_deref()
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty())?
        .to_string();
    Some(BetweenEdsTurn {
        between,
        case,
        from_ed,
    })
}

/// Whether `msg` is the notice of a mail its ED was only copied on (`copy`), wherever it is in it.
pub fn is_copy_notice(msg: &Message) -> bool {
    matches!(notice_kind(msg), Ok(Some(COPY_NOTICE)))
}

/// The name of the ED that wrote the mail `msg` is a copy of, when it is another ED of the legal
/// entity `chart` than `ed`, whose conscious this is. Such a copy runs no turn (decided 2026-12-22,
/// FINDINGS A-530): what two EDs of one legal entity have to tell each other goes by the path
/// between them, so a turn of the copy acts a second time on what its ED already knows, as a new
/// owner that wrote twice to a passed case's contact did. The router copied it to cognition as it
/// delivered it, so it is in its conversation's history when someone writes there. None for any
/// other message: a copy written by a person or by an ED with no position, the ED's own, another
/// notice.
pub fn copy_by_a_fellow_ed(msg: &Message, chart: &OrgChart, ed: &str) -> Option<String> {
    if !is_copy_notice(msg) {
        return None;
    }
    let writer = msg
        .meta
        .src_ilk
        .as_deref()
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty())?;
    chart.fellow_ed(ed, writer).map(|member| member.label())
}

/// The thread of the conversation between EDs about the case `reference`.
pub fn case_thread(reference: &CaseRef) -> String {
    format!("{CASE_THREAD_PREFIX}{reference}")
}

/// The node of the conscious of the ED `ed`, in identity's SHM (`ilks`): the agent ILK whose
/// `work_role` is `conscious` and that works for `ed`, by its `handler_node`.
pub fn conscious_of(ilks: &[IdentityIlkOption], ed: &str) -> Option<String> {
    let ed = ed.trim();
    ilks.iter()
        .filter(|ilk| ilk.work_role.as_deref() == Some(SPEAKS_AS_WORK_ROLE))
        .filter(|ilk| {
            ilk.works_for
                .as_deref()
                .is_some_and(|person| person.trim().eq_ignore_ascii_case(ed))
        })
        .filter_map(|ilk| {
            ilk.handler_node
                .as_deref()
                .map(str::trim)
                .filter(|node| !node.is_empty())
        })
        .min()
        .map(str::to_string)
}

/// The ED whose conscious runs on the node `node`, in identity's SHM (`ilks`): what the conscious's
/// agent ILK works for.
pub fn ed_of_conscious(ilks: &[IdentityIlkOption], node: &str) -> Option<String> {
    let node = node.trim();
    ilks.iter()
        .filter(|ilk| ilk.work_role.as_deref() == Some(SPEAKS_AS_WORK_ROLE))
        .filter(|ilk| {
            ilk.handler_node
                .as_deref()
                .is_some_and(|handler| handler.trim() == node)
        })
        .find_map(|ilk| {
            ilk.works_for
                .as_deref()
                .map(str::trim)
                .filter(|ed| !ed.is_empty())
                .map(str::to_string)
        })
}

/// The conversation with the ED `ed`, whose conscious is `node`, in `thread`: as a case holds it.
pub fn internal_conversation(thread: &str, ed: &str, node: &str) -> CapabilityConversation {
    CapabilityConversation {
        thread_id: thread.to_string(),
        person_ilk: Some(ed.to_string()),
        io_node: node.to_string(),
        ich: None,
        channel: Some(INTERNAL_CHANNEL.to_string()),
        takes_answer: false,
        sender_name: None,
        others_read: false,
    }
}

/// Whether `conversation` is one with another ED, by the internal path.
pub fn is_internal(conversation: &CapabilityConversation) -> bool {
    conversation.channel.as_deref() == Some(INTERNAL_CHANNEL)
}

/// The conversation's last turns as a pass carries them: the memory package's, then the message
/// answered (`current`, its writer and text) when there is one, the last `PASS_TURNS_MAX`. A pass
/// that forwards the message answered gives no `current`: it goes once (FINDINGS A-497). `ed` is
/// how the turns the ED sent name it; `named` names a writer the package gives no name, by their
/// ILK, as a case names its people (never the ILK in a text, FINDINGS A-497).
pub fn pass_history(
    recent: &[MemoryTurn],
    current: Option<(String, String)>,
    ed: &str,
    named: impl Fn(&str) -> String,
) -> Vec<PassTurn> {
    let party = |party: Option<&MemoryTurnParty>| match party {
        Some(MemoryTurnParty {
            name: Some(name), ..
        }) if !name.trim().is_empty() => name.trim().to_string(),
        Some(MemoryTurnParty { ilk: Some(ilk), .. }) => named(ilk),
        _ => "someone".to_string(),
    };
    let mut turns: Vec<PassTurn> = recent
        .iter()
        .filter(|turn| !turn.text.trim().is_empty())
        .map(|turn| PassTurn {
            from: match turn.direction {
                MemoryTurnDirection::Out => ed.to_string(),
                _ => party(turn.writer.as_ref()),
            },
            text: cut(&turn.text, PASS_TURN_TEXT_MAX_CHARS),
            at: turn.ts.clone(),
        })
        .collect();
    if let Some((from, text)) = current.filter(|(_, text)| !text.trim().is_empty()) {
        turns.push(PassTurn {
            from,
            text: cut(&text, PASS_TURN_TEXT_MAX_CHARS),
            at: Utc::now().to_rfc3339(),
        });
    }
    let past = turns.len().saturating_sub(PASS_TURNS_MAX);
    turns.drain(..past);
    turns
}

fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}…")
}

/// A matter's count as the model reads it, from its `MATTER_COUNT_SHOWN_FROM`th message (FINDINGS
/// A-550): how many messages between EDs went on it, and since when. A fact alone: what to make
/// of it is the model's, by its tools' cards and its place in the structure.
pub fn matter_count_fact(count: u32, since_ms: i64) -> Option<String> {
    if count < MATTER_COUNT_SHOWN_FROM {
        return None;
    }
    let since = DateTime::<Utc>::from_timestamp_millis(since_ms)
        .map(|at| at.format("%Y-%m-%d %H:%M UTC").to_string())?;
    Some(format!(
        "{count} messages between EDs on this matter since {since}"
    ))
}

/// A turn's time as the block shows it: `2026-12-13 10:31 UTC`, or as it came.
fn shown_at(at: &str) -> String {
    DateTime::parse_from_rfc3339(at)
        .map(|at| {
            at.with_timezone(&Utc)
                .format("%Y-%m-%d %H:%M UTC")
                .to_string()
        })
        .unwrap_or_else(|_| at.to_string())
}

/// The block a message from another ED of the legal entity puts ahead of it in the receiver's turn:
/// what it is, how to answer it, and for a pass the problem, the contact and the conversation so
/// far, with the case the receiver keeps for it (`own_case`) or how to open one. Who sent it, and
/// their position, the message's line says.
pub fn between_eds_prompt_block(turn: &BetweenEdsTurn, own_case: Option<&CaseId>) -> String {
    let mut lines = vec!["A message from another ED of your legal entity:".to_string()];
    match turn.between.kind {
        BetweenEdsKind::Consult => lines.push(
            "It is a consult: they ask you to resolve something, privately. The problem and its \
             contact stay theirs: you never write to their contact. Your answer goes back to them \
             in this conversation; write only your own part."
                .to_string(),
        ),
        BetweenEdsKind::Answer => lines.push(
            "It answers what you or your case asked them. What goes to your contact you tell them \
             yourself (case_tell). Your own answer goes back to this ED: leave it unanswered \
             (no_answer) when they need nothing more, and never thank them."
                .to_string(),
        ),
        BetweenEdsKind::Pass => lines.push(
            "It is a pass: the problem is yours now, and so is its contact. Never send it back to \
             whoever passed it: solve it, pass it to its owner in the structure, or escalate to \
             your boss. Your answer goes back to the ED who passed it: leave it unanswered \
             (no_answer) unless they must know something."
                .to_string(),
        ),
    }
    if let Some(pass) = &turn.between.pass {
        lines.push(format!("The problem: {}", pass.what));
        let told = if pass.contact.channel.as_deref() == Some("email") {
            "They were told you handle it, with you in copy: their answer to that introduction \
             reaches you through your case, and you answer them there. When they should hear from \
             you first, write to them (case_write, naming your case)."
        } else {
            "They were told you handle it and will write to them: write to them now (case_write, \
             naming your case)."
        };
        lines.push(format!("The contact: {}. {told}", pass.contact.line()));
        if !pass.log.is_empty() {
            lines.push("The case's log, as the ED who passed it kept it:".to_string());
            lines.extend(pass.log.iter().map(|line| format!("- {line}")));
        }
        if pass.history.is_empty() {
            lines.push(
                "The conversation with the contact did not come with it: it was passed from \
                 another conversation."
                    .to_string(),
            );
        } else {
            lines.push("The conversation with the contact so far, oldest first:".to_string());
            lines.extend(pass.history.iter().map(|turn| {
                if turn.at.is_empty() {
                    format!("- {}: {}", turn.from, turn.text)
                } else {
                    format!("- {} · {}: {}", shown_at(&turn.at), turn.from, turn.text)
                }
            }));
        }
        lines.push(match own_case {
            Some(case) => format!("Your case for it: {case}."),
            None => "Open your case for it now (case_open): it is for the contact, and their \
                     answers reach you through it."
                .to_string(),
        });
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use serde_json::json;

    use super::*;

    const LAURA_SUR: &str = "ilk:5b0c1d2e-0000-4000-8000-00000000a001";
    const LAURA_GATE: &str = "ilk:5b0c1d2e-0000-4000-8000-00000000a002";

    fn ilk(
        id: &str,
        works_for: Option<&str>,
        role: Option<&str>,
        node: Option<&str>,
    ) -> IdentityIlkOption {
        IdentityIlkOption {
            ilk_id: id.to_string(),
            tenant_id: "tnt:pruebas".to_string(),
            display_name: None,
            handler_node: node.map(str::to_string),
            registration_status: "complete".to_string(),
            ilk_type: "agent".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: false,
            works_for: works_for.map(str::to_string),
            work_role: role.map(str::to_string),
            document_hash: None,
        }
    }

    fn message(context: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid".to_string(),
                src_l2_name: Some("AI.ed4pxghfvw@worker1".to_string()),
                dst: Destination::Unicast("AI.ed4vapijnu@worker1".to_string()),
                ttl: 16,
                trace_id: "trace".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                src_ilk: Some(LAURA_GATE.to_string()),
                thread_id: Some("thread:case:x".to_string()),
                context: Some(context),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "este cliente quiere comprar"}),
        }
    }

    /// An ED's conscious is found by the ED, and the ED by its conscious's node, in identity's SHM.
    #[test]
    fn an_eds_conscious_is_found_both_ways() {
        let ilks = vec![
            ilk(
                "ilk:a",
                Some(LAURA_SUR),
                Some("conscious"),
                Some("AI.ed4vapijnu@worker1"),
            ),
            ilk(
                "ilk:b",
                Some(LAURA_SUR),
                Some("capability"),
                Some("WF.x.ed4vapijnu@worker1"),
            ),
            ilk(
                "ilk:c",
                Some(LAURA_GATE),
                Some("conscious"),
                Some("AI.ed4pxghfvw@worker1"),
            ),
        ];
        assert_eq!(
            conscious_of(&ilks, LAURA_SUR).as_deref(),
            Some("AI.ed4vapijnu@worker1")
        );
        assert_eq!(
            ed_of_conscious(&ilks, "AI.ed4pxghfvw@worker1").as_deref(),
            Some(LAURA_GATE)
        );
        assert_eq!(ed_of_conscious(&ilks, "WF.x.ed4vapijnu@worker1"), None);
        assert_eq!(conscious_of(&ilks, "ilk:nobody"), None);
    }

    /// A message between EDs is read only whole: its kind, its case and its sender.
    #[test]
    fn a_message_between_eds_is_read_only_whole() {
        let reference = CaseRef::draw();
        let root = CaseRef::draw();
        let whole = message(json!({
            "between_eds": {"kind": "consult"},
            "case": {"ref": reference.as_str(), "root": root.as_str()}
        }));
        let turn = between_eds_of(&whole).expect("a message between EDs");
        assert_eq!(turn.between, BetweenEds::of(BetweenEdsKind::Consult));
        assert_eq!(turn.case.root, root);
        assert_eq!(turn.from_ed, LAURA_GATE);
        let no_case = message(json!({"between_eds": {"kind": "consult"}}));
        assert!(says_between_eds(&no_case));
        assert_eq!(between_eds_of(&no_case), None);
        let odd = message(
            json!({"between_eds": {"kind": "gossip"}, "case": {"ref": reference.as_str(), "root": root.as_str()}}),
        );
        assert_eq!(between_eds_of(&odd), None);
        assert!(!says_between_eds(&message(json!({"io": {}}))));
    }

    /// The copy of a mail another ED of the legal entity wrote is told by its writer, wherever this
    /// ED is in it: not the ED's own, a person's, or an ED's with no position, and no other notice.
    #[test]
    fn a_copy_another_ed_of_the_legal_entity_wrote_is_told_by_its_writer() {
        use crate::org_chart::tests::{papeles_source, CARLOS, LAURA, PEDRO, TEMPORAL};
        use crate::org_chart::OrgChartRead;

        let OrgChartRead::Read(chart) = papeles_source().read().expect("the structure") else {
            panic!("the structure is read");
        };
        let from = |context: Value, writer: Option<&str>| {
            let mut msg = message(context);
            msg.meta.src_ilk = writer.map(str::to_string);
            msg
        };
        let copy = |place: &str, writer: Option<&str>| {
            from(
                json!({"io": {"notice": {"kind": "copy", "detail": {"place": place}}}}),
                writer,
            )
        };
        for place in ["ed_answer", "cc", "bcc_or_list"] {
            let msg = copy(place, Some(TEMPORAL));
            assert!(is_copy_notice(&msg));
            assert_eq!(
                copy_by_a_fellow_ed(&msg, &chart, LAURA).as_deref(),
                Some("Temporal"),
                "{place}"
            );
        }
        for writer in [Some(LAURA), Some(CARLOS), Some(PEDRO), Some("  "), None] {
            assert_eq!(
                copy_by_a_fellow_ed(&copy("cc", writer), &chart, LAURA),
                None,
                "{writer:?}"
            );
        }
        for context in [
            json!({"io": {"notice": {"kind": "bounce"}}}),
            json!({"io": {"notice": {"kind": "machine"}}}),
            json!({"io": {"notice": null}}),
            json!({"io": {}}),
        ] {
            let msg = from(context, Some(TEMPORAL));
            assert!(!is_copy_notice(&msg));
            assert_eq!(copy_by_a_fellow_ed(&msg, &chart, LAURA), None);
        }
    }

    /// A pass's block names the problem, the contact and the conversation, and the case kept for it.
    #[test]
    fn a_pass_reads_with_its_history() {
        let turn = BetweenEdsTurn {
            between: BetweenEds {
                kind: BetweenEdsKind::Pass,
                pass: Some(Pass {
                    what: "a quote for 40 reams".to_string(),
                    log: vec!["You were asked for a quote.".to_string()],
                    contact: PassContact {
                        ilk: "ilk:juan".to_string(),
                        name: Some("Juan Perez".to_string()),
                        channel: Some("email".to_string()),
                    },
                    history: pass_history(
                        &[],
                        Some((
                            "Juan Perez".to_string(),
                            "¿precio por 40 resmas?".to_string(),
                        )),
                        "Laura Gate",
                        |ilk| ilk.to_string(),
                    ),
                }),
            },
            case: CaseReference {
                reference: CaseRef::draw(),
                root: CaseRef::draw(),
            },
            from_ed: LAURA_GATE.to_string(),
        };
        let block = between_eds_prompt_block(&turn, None);
        assert!(block.contains("It is a pass"), "{block}");
        assert!(
            block.contains("The contact: Juan Perez (email). They were told"),
            "{block}"
        );
        assert!(!block.contains("ilk:juan"), "{block}");
        assert!(
            block.contains("Juan Perez: ¿precio por 40 resmas?"),
            "{block}"
        );
        assert!(block.contains("case_open"), "{block}");
        let id = CaseId::parse("c4m2xa").expect("an id");
        assert!(between_eds_prompt_block(&turn, Some(&id)).contains("Your case for it: c4m2xa."));
    }

    /// FINDINGS A-497: a pass's history names a writer the memory package gives no name as a case
    /// names its people, never by ILK; the ED's own turns by the ED; and the message answered last.
    #[test]
    fn a_pass_history_names_no_one_by_ilk() {
        let turn = |direction: &str, writer: Value, text: &str| -> MemoryTurn {
            serde_json::from_value(json!({
                "direction": direction, "writer": writer, "text": text,
                "ts": "2026-12-13T10:31:00Z"
            }))
            .expect("a memory turn")
        };
        let recent = [
            turn("in", json!({"ilk": "ilk:ana"}), "¿Firmamos la provisión?"),
            turn("out", json!({"ilk": "ilk:laura"}), "Lo veo y te digo."),
            turn(
                "in",
                json!({"ilk": "ilk:juan", "name": "Juan Perez"}),
                "Yo también.",
            ),
        ];
        let history = pass_history(
            &recent,
            Some(("email://ana@lab.test".to_string(), "¿Y?".to_string())),
            "Laura Gate",
            |ilk| match ilk {
                "ilk:ana" => "email://ana@lab.test".to_string(),
                other => other.to_string(),
            },
        );
        let from: Vec<&str> = history.iter().map(|turn| turn.from.as_str()).collect();
        assert_eq!(
            from,
            [
                "email://ana@lab.test",
                "Laura Gate",
                "Juan Perez",
                "email://ana@lab.test"
            ]
        );
        assert_eq!(history.last().map(|turn| turn.text.as_str()), Some("¿Y?"));
        assert!(
            pass_history(&recent, None, "Laura Gate", |ilk| ilk.to_string())
                .iter()
                .all(|turn| turn.text != "¿Y?")
        );
    }

    /// A contact is named by their name and the medium they talked by, with no address
    /// (docs/ich-and-identifiers-v1.md §7.2); by ILK only when the pass brings no name.
    #[test]
    fn a_pass_contact_reads_by_its_name_and_medium() {
        let contact = |name: Option<&str>, channel: Option<&str>| PassContact {
            ilk: "ilk:ana".to_string(),
            name: name.map(str::to_string),
            channel: channel.map(str::to_string),
        };
        assert_eq!(
            contact(Some("Ana López"), Some("email")).line(),
            "Ana López (email)"
        );
        assert_eq!(contact(Some("Ana López"), None).line(), "Ana López");
        assert_eq!(contact(None, Some("slack")).line(), "ilk:ana (slack)");
        assert_eq!(contact(None, None).line(), "ilk:ana");
        // A pass written before carried an address: it is not read.
        let old: PassContact = serde_json::from_value(json!({
            "ilk": "ilk:ana", "name": "Ana López", "channel": "email",
            "ich": "email://ana@lab.test"
        }))
        .expect("a contact");
        assert_eq!(old.line(), "Ana López (email)");
    }
}
