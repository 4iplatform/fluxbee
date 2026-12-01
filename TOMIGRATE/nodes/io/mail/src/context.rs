//! A mail's `meta.context.io` (docs/digital-executive-v1-stage-4.md §3.4): its channel, its
//! mailbox, its sender, its thread, the people in it, its notice, and what its reply needs, which
//! the AI's reply carries back (`reply_target`), so the node keeps no state.
//!
//! ```json
//! {
//!   "channel": "email",
//!   "entrypoint": {"mailbox": "laura@acme.example"},
//!   "sender": {"address": "juan@client.example", "name": "Juan Pérez", "ed": false},
//!   "conversation": {"thread_id": "thread:sha256:…", "subject": "March delivery"},
//!   "message": {"id": "<abc@client.example>", "date": "2026-11-28T14:02:11Z"},
//!   "people": {"to": [{"address": "laura@acme.example", "name": "Laura"}], "cc": []},
//!   "notice": null,
//!   "reply_target": {"kind": "mail_reply", "params": {"message_id": "<abc@client.example>",
//!     "references": ["<root@client.example>"], "to": ["juan@client.example"], "cc": [],
//!     "subject": "Re: March delivery"}}
//! }
//! ```
//!
//! A notice's message (a copy, a machine's mail, a bounce, one past the loop bound) carries no
//! `reply_target`: it is kept, and never answered (§4).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::parse::{normalize_address, MailAddress, ParsedMail};

/// The channel of mail (`meta.context.io.channel`, the identity channel type).
pub const MAIL_CHANNEL: &str = "email";
/// The kind of a mail's reply target.
pub const MAIL_REPLY_KIND: &str = "mail_reply";
/// At most this many references go on: the first, which roots the thread, and the latest.
const MAX_REFERENCES: usize = 20;

/// A notice's kind (docs/io/io-common.md, `notice`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// The ED was only copied: `Cc`, `Bcc`, a list; or the mail comes from its own address.
    Copy,
    /// A mail no person wrote ([`crate::machine`]).
    Machine,
    /// A delivery report, or a recipient the mailbox's own server refused at the send
    /// ([`refusal_notice`]).
    Bounce,
    /// One past the loop bound ([`crate::loop_bound`]).
    LoopBound,
}

/// A mail the ED keeps and does not answer: `meta.context.io.notice`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub kind: NoticeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// Where a recipient was refused, as a refusal's bounce names it (`detail.at`): at the send, by
/// the mailbox's own server (SMTP's `RCPT TO`).
pub const REFUSED_AT_SEND: &str = "send";

/// The notice a reply's recipient that the mailbox's own server refused at the send reaches the
/// ED as (FINDINGS A-380): a bounce, as a delivery report is, whose detail names the recipient, the
/// server's reply and where it was refused (`at: "send"`). A delivery report's bounce names its
/// failed recipients instead ([`notice_for`]).
pub fn refusal_notice(recipient: &str, reply: &str) -> Notice {
    Notice {
        kind: NoticeKind::Bounce,
        detail: Some(json!({
            "recipient": recipient,
            "reply": reply,
            "at": REFUSED_AT_SEND,
        })),
    }
}

/// The bound a mail's sender is past ([`crate::loop_bound`]): its address, and the numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopBoundHit {
    pub address: String,
    pub answers: u32,
    pub minutes: u32,
}

/// The notice `mail` reaches the ED as, if any, the first that holds: a bounce (a delivery
/// status, naming the failed recipients), a machine's mail (naming its marks), a copy (naming the
/// ED's place), one past the loop bound. None for a mail the ED is to answer.
pub fn notice_for(
    mail: &ParsedMail,
    place: crate::place::Place,
    loop_bound: Option<&LoopBoundHit>,
) -> Option<Notice> {
    if let Some(report) = mail
        .report
        .as_ref()
        .filter(|report| report.is_delivery_status())
    {
        let mut detail = json!({"failed_recipients": report.failed_recipients});
        if let Some(action) = report.action.as_deref() {
            detail["action"] = json!(action);
        }
        if let Some(status) = report.status.as_deref() {
            detail["status"] = json!(status);
        }
        return Some(Notice {
            kind: NoticeKind::Bounce,
            detail: Some(detail),
        });
    }
    let marks = crate::machine::machine_marks(mail);
    if !marks.is_empty() {
        return Some(Notice {
            kind: NoticeKind::Machine,
            detail: Some(json!({"marks": marks})),
        });
    }
    if let Some(place) = place.copy_detail() {
        return Some(Notice {
            kind: NoticeKind::Copy,
            detail: Some(json!({"place": place})),
        });
    }
    loop_bound.map(|hit| Notice {
        kind: NoticeKind::LoopBound,
        detail: Some(json!({
            "address": hit.address,
            "answers": hit.answers,
            "minutes": hit.minutes,
        })),
    })
}

/// One person of a mail as the context names them: the address, and the name identity holds for
/// it, if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailPerson {
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// What a reply needs (`reply_target.params`): the mail answered, its references, the reply's
/// recipients and subject. Ids carry their angle brackets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailReplyTarget {
    /// The mail answered: the reply's `In-Reply-To`.
    pub message_id: String,
    /// The answered mail's `References` (its `In-Reply-To` when it has none): the reply's
    /// `References` are these and `message_id`.
    #[serde(default)]
    pub references: Vec<String>,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    pub subject: String,
}

impl MailReplyTarget {
    /// The reply target as the context carries it: `{kind: "mail_reply", params}`.
    pub fn to_value(&self) -> Value {
        json!({"kind": MAIL_REPLY_KIND, "params": self})
    }

    /// The target in a message's `meta.context` (`io.reply_target`), when its kind is
    /// `mail_reply` and its params read.
    pub fn from_meta_context(meta_context: &Value) -> Option<Self> {
        let target = meta_context.get("io")?.get("reply_target")?;
        if target.get("kind").and_then(Value::as_str) != Some(MAIL_REPLY_KIND) {
            return None;
        }
        let target: Self = serde_json::from_value(target.get("params")?.clone()).ok()?;
        (!target.message_id.trim().is_empty() && !target.to.is_empty()).then_some(target)
    }

    /// The reply's `References`, without angle brackets: these references and the mail answered,
    /// at most twenty (the first, which roots the thread, and the latest).
    pub fn reply_references(&self) -> Vec<String> {
        let mut references: Vec<String> = self
            .references
            .iter()
            .map(|id| bare_id(id))
            .filter(|id| !id.is_empty())
            .collect();
        let answered = bare_id(&self.message_id);
        if !references.contains(&answered) {
            references.push(answered);
        }
        if references.len() > MAX_REFERENCES {
            let root = references[0].clone();
            let latest = references.split_off(references.len() - (MAX_REFERENCES - 1));
            references = std::iter::once(root).chain(latest).collect();
        }
        references
    }

    /// The reply's thread root, without angle brackets: the first of its references.
    pub fn thread_root(&self) -> String {
        self.reply_references()
            .into_iter()
            .next()
            .unwrap_or_default()
    }
}

/// `<id>`.
pub fn angle_id(id: &str) -> String {
    format!("<{}>", bare_id(id))
}

/// An id without its angle brackets.
pub fn bare_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_string()
}

/// The reply's subject: `Re: ` once, before the subject without its reply prefixes (`Re:`,
/// `RE:`, `Re[2]:`, and their forms `AW:`, `RES:`, `R:`, `RIF:`, `SV:`, `Antw:`).
pub fn reply_subject(subject: &str) -> String {
    let mut rest = subject.trim();
    loop {
        let Some((head, tail)) = rest.split_once(':') else {
            break;
        };
        let head = head.trim().to_lowercase();
        let word = head.split(['[', '(']).next().unwrap_or_default().trim();
        // A count after the word: `Re[2]:`, `Re(3):`.
        let count = head[word.len()..].trim();
        let counted = count.is_empty()
            || (count.len() > 2
                && count.starts_with(['[', '('])
                && count.ends_with([']', ')'])
                && count[1..count.len() - 1]
                    .chars()
                    .all(|ch| ch.is_ascii_digit()));
        if ["re", "aw", "res", "r", "rif", "sv", "antw"].contains(&word) && counted {
            rest = tail.trim_start();
        } else {
            break;
        }
    }
    if rest.is_empty() {
        "Re:".to_string()
    } else {
        format!("Re: {rest}")
    }
}

/// A reply's recipients: `To` = the sender (its `Reply-To`, when it names one) and the mail's
/// `To`; `Cc` = the mail's `Cc`; each without the mailbox's own address and without repeats.
pub fn reply_recipients(mail: &ParsedMail, mailbox: &str) -> (Vec<String>, Vec<String>) {
    let mailbox = normalize_address(mailbox);
    let mut seen = vec![mailbox];
    let mut take = |addresses: &[&MailAddress]| -> Vec<String> {
        let mut out = Vec::new();
        for address in addresses {
            if !seen.contains(&address.address) {
                seen.push(address.address.clone());
                out.push(address.address.clone());
            }
        }
        out
    };
    let sender: Vec<&MailAddress> = if mail.reply_to.is_empty() {
        mail.from.iter().collect()
    } else {
        mail.reply_to.iter().collect()
    };
    let mut to = take(&sender);
    to.extend(take(&mail.to.iter().collect::<Vec<_>>()));
    let cc = take(&mail.cc.iter().collect::<Vec<_>>());
    (to, cc)
}

/// The reply target of `mail`, received in `mailbox`.
pub fn reply_target_of(mail: &ParsedMail, mailbox: &str) -> MailReplyTarget {
    let (to, cc) = reply_recipients(mail, mailbox);
    let references = if mail.references.is_empty() {
        mail.in_reply_to.clone()
    } else {
        mail.references.clone()
    };
    MailReplyTarget {
        message_id: angle_id(&mail.id()),
        references: references.iter().map(|id| angle_id(id)).collect(),
        to,
        cc,
        subject: reply_subject(&mail.subject),
    }
}

/// What a mail's `meta.context.io` says, besides what the mail itself says: who the sender is to
/// identity, the names identity holds for the people, the thread, the notice, the reply target.
#[derive(Debug, Clone)]
pub struct MailContextFacts {
    /// The ED's address, the mailbox the mail was read from.
    pub mailbox: String,
    pub thread_id: String,
    /// Whether the sender is an ED (identity's virtual flag).
    pub sender_is_ed: bool,
    pub to: Vec<MailPerson>,
    pub cc: Vec<MailPerson>,
    pub notice: Option<Notice>,
    /// None for a notice's message.
    pub reply_target: Option<MailReplyTarget>,
}

/// The mail's `meta.context.io` object (§3.4).
pub fn mail_io_context(mail: &ParsedMail, facts: &MailContextFacts) -> Value {
    let sender = mail.from.as_ref();
    let date = mail
        .date
        .map(|date| mail_parser::DateTime::from_timestamp(date).to_rfc3339());
    let mut io = json!({
        "channel": MAIL_CHANNEL,
        "entrypoint": {"mailbox": normalize_address(&facts.mailbox)},
        "sender": {
            "address": sender.map(|sender| sender.address.clone()),
            "name": sender.and_then(|sender| sender.name.clone()),
            "ed": facts.sender_is_ed,
        },
        "conversation": {"thread_id": facts.thread_id, "subject": mail.subject},
        "message": {"id": angle_id(&mail.id()), "date": date},
        "people": {"to": facts.to, "cc": facts.cc},
        "notice": facts.notice,
    });
    if let Some(target) = facts.reply_target.as_ref() {
        io["reply_target"] = target.to_value();
    }
    io
}

/// The people of `mail`'s `To` and `Cc`, each with the name `name_of` finds for its address
/// (identity's, never the mail's own: §3.2).
pub fn mail_people(
    mail: &ParsedMail,
    name_of: &dyn Fn(&str) -> Option<String>,
) -> (Vec<MailPerson>, Vec<MailPerson>) {
    let person = |address: &MailAddress| MailPerson {
        address: address.address.clone(),
        name: name_of(&address.address),
    };
    (
        mail.to.iter().map(person).collect(),
        mail.cc.iter().map(person).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_mail;
    use crate::parse::tests::{mail, plain_mail};

    #[test]
    fn a_reply_answers_the_sender_and_the_to_and_copies_the_cc_without_the_ed() {
        let parsed = parse_mail(&plain_mail()).unwrap();
        let (to, cc) = reply_recipients(&parsed, "LAURA@acme.example");
        assert_eq!(to, vec!["juan@client.example", "ana@client.example"]);
        assert_eq!(cc, vec!["pedro@acme.example"]);

        // A Reply-To takes the sender's place; nobody is named twice.
        let parsed = parse_mail(&mail(&[
            "From: juan@client.example",
            "Reply-To: sales@client.example",
            "To: laura@acme.example, sales@client.example",
            "Cc: juan@client.example, laura@acme.example",
            "Subject: x",
            "",
            "body",
        ]))
        .unwrap();
        let (to, cc) = reply_recipients(&parsed, "laura@acme.example");
        assert_eq!(to, vec!["sales@client.example"]);
        assert_eq!(cc, vec!["juan@client.example"]);
    }

    #[test]
    fn the_reply_subject_carries_a_single_re() {
        for (subject, reply) in [
            ("March delivery", "Re: March delivery"),
            ("Re: March delivery", "Re: March delivery"),
            ("RE: Re: re:March delivery", "Re: March delivery"),
            ("Re[2]: March delivery", "Re: March delivery"),
            ("AW: Delivery", "Re: Delivery"),
            ("RES: Delivery", "Re: Delivery"),
            ("R: Delivery", "Re: Delivery"),
            ("Fwd: Prices", "Re: Fwd: Prices"),
            ("Ratio: 2:1", "Re: Ratio: 2:1"),
            ("", "Re:"),
        ] {
            assert_eq!(reply_subject(subject), reply, "{subject}");
        }
    }

    #[test]
    fn the_reply_target_names_what_the_reply_needs() {
        let parsed = parse_mail(&plain_mail()).unwrap();
        let target = reply_target_of(&parsed, "laura@acme.example");
        assert_eq!(
            target,
            MailReplyTarget {
                message_id: "<abc@client.example>".to_string(),
                references: vec![
                    "<root@client.example>".to_string(),
                    "<prev@acme.example>".to_string()
                ],
                to: vec![
                    "juan@client.example".to_string(),
                    "ana@client.example".to_string()
                ],
                cc: vec!["pedro@acme.example".to_string()],
                subject: "Re: March delivery".to_string(),
            }
        );
        assert_eq!(
            target.reply_references(),
            vec![
                "root@client.example",
                "prev@acme.example",
                "abc@client.example"
            ]
        );
        assert_eq!(target.thread_root(), "root@client.example");

        // It round-trips through the context the AI's reply carries back.
        let context = json!({"io": {"reply_target": target.to_value()}});
        assert_eq!(MailReplyTarget::from_meta_context(&context), Some(target));
        let other = json!({"io": {"reply_target": {"kind": "wapp_post", "params": {}}}});
        assert_eq!(MailReplyTarget::from_meta_context(&other), None);
    }

    #[test]
    fn the_notice_is_a_bounce_a_machines_mail_a_copy_or_one_past_the_bound() {
        use crate::parse::tests::bounce_mail;
        use crate::place::{place_of, Place};

        let bounce = parse_mail(&bounce_mail()).unwrap();
        let notice = notice_for(&bounce, place_of(&bounce, "laura@lab.test"), None).unwrap();
        assert_eq!(notice.kind, NoticeKind::Bounce);
        assert_eq!(
            notice.detail,
            Some(json!({
                "failed_recipients": ["nobody@far.example"],
                "action": "failed",
                "status": "5.1.1"
            }))
        );

        let robot = parse_mail(&mail(&[
            "From: robot@lab.test",
            "To: laura@lab.test",
            "Subject: Re: x",
            "Auto-Submitted: auto-replied",
            "",
            "Thanks for your mail.",
        ]))
        .unwrap();
        let notice = notice_for(&robot, Place::Addressed, None).unwrap();
        assert_eq!(notice.kind, NoticeKind::Machine);
        assert_eq!(
            notice.detail,
            Some(json!({"marks": ["auto-submitted: auto-replied"]}))
        );

        let person = parse_mail(&plain_mail()).unwrap();
        assert_eq!(notice_for(&person, Place::Addressed, None), None);
        assert_eq!(
            notice_for(&person, Place::Cc, None),
            Some(Notice {
                kind: NoticeKind::Copy,
                detail: Some(json!({"place": "cc"}))
            })
        );
        let hit = LoopBoundHit {
            address: "juan@client.example".to_string(),
            answers: 5,
            minutes: 10,
        };
        assert_eq!(
            notice_for(&person, Place::Addressed, Some(&hit)),
            Some(Notice {
                kind: NoticeKind::LoopBound,
                detail: Some(
                    json!({"address": "juan@client.example", "answers": 5, "minutes": 10})
                )
            })
        );
        // A copy is a copy, bound or not.
        assert_eq!(
            notice_for(&person, Place::BccOrList, Some(&hit)).map(|notice| notice.kind),
            Some(NoticeKind::Copy)
        );
    }

    #[test]
    fn a_recipient_refused_at_the_send_is_a_bounce_naming_it_and_the_servers_reply() {
        let notice = refusal_notice("nobody@far.example", "550 5.1.1 unknown user");
        assert_eq!(
            serde_json::to_value(&notice).unwrap(),
            json!({
                "kind": "bounce",
                "detail": {
                    "recipient": "nobody@far.example",
                    "reply": "550 5.1.1 unknown user",
                    "at": "send"
                }
            })
        );
    }

    #[test]
    fn a_long_thread_keeps_its_root_and_latest_references() {
        let target = MailReplyTarget {
            message_id: "<m30@x>".to_string(),
            references: (0..30).map(|n| format!("<m{n}@x>")).collect(),
            to: vec!["a@x".to_string()],
            cc: Vec::new(),
            subject: "Re: x".to_string(),
        };
        let references = target.reply_references();
        assert_eq!(references.len(), 20);
        assert_eq!(references[0], "m0@x");
        assert_eq!(references[19], "m30@x");
        assert_eq!(references[1], "m12@x");
    }

    #[test]
    fn the_context_has_the_designs_shape() {
        let parsed = parse_mail(&plain_mail()).unwrap();
        let (to, cc) = mail_people(&parsed, &|address| {
            (address == "laura@acme.example").then(|| "Laura".to_string())
        });
        let target = reply_target_of(&parsed, "laura@acme.example");
        let facts = MailContextFacts {
            mailbox: "Laura@acme.example".to_string(),
            thread_id: "thread:sha256:t".to_string(),
            sender_is_ed: false,
            to,
            cc,
            notice: None,
            reply_target: Some(target.clone()),
        };
        let io = mail_io_context(&parsed, &facts);
        assert_eq!(
            io,
            json!({
                "channel": "email",
                "entrypoint": {"mailbox": "laura@acme.example"},
                "sender": {"address": "juan@client.example", "name": "Juan Pérez", "ed": false},
                "conversation": {"thread_id": "thread:sha256:t", "subject": "March delivery"},
                "message": {"id": "<abc@client.example>", "date": "2026-11-28T14:02:11Z"},
                "people": {
                    "to": [
                        {"address": "laura@acme.example", "name": "Laura"},
                        {"address": "ana@client.example"}
                    ],
                    "cc": [{"address": "pedro@acme.example"}]
                },
                "notice": null,
                "reply_target": target.to_value(),
            })
        );

        // A notice's message carries the notice and no reply target.
        let notice = Notice {
            kind: NoticeKind::Copy,
            detail: Some(json!({"place": "cc"})),
        };
        let io = mail_io_context(
            &parsed,
            &MailContextFacts {
                notice: Some(notice),
                reply_target: None,
                ..facts
            },
        );
        assert_eq!(
            io["notice"],
            json!({"kind": "copy", "detail": {"place": "cc"}})
        );
        assert!(io.get("reply_target").is_none());
    }
}
