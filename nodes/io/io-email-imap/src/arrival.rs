//! A mail made an arrival (docs/io/io-email-imap-v1.md §7, §8), and the notice of a recipient the
//! server refused at a send (§10).

use chrono::{DateTime, FixedOffset, SecondsFormat, Utc};
use io_email::{Mail, Notice};
use io_skeleton::serde_json::{self, Value};
use io_skeleton::{Arrival, Conversation, File, Writer};

use crate::index::Found;
use crate::smtp::Refused;

/// The reply kind of an answer to a mail (§7).
pub(crate) const MAIL_REPLY: &str = "mail_reply";
/// The reply kind of a mail the ED writes first (§11).
pub(crate) const MAIL_NEW: &str = "mail_new";
/// The name of the IO's own data in `meta.context.io` (§7).
const NOTICE: &str = "notice";

/// Where a mail sits in the mailbox, for the id of a mail that carries none.
pub(crate) struct Place {
    pub uid_validity: u32,
    pub uid: u32,
    /// The server's INTERNALDATE, for a mail with no `Date`.
    pub internal: Option<DateTime<FixedOffset>>,
}

impl Place {
    /// When the server took the mail, in ms: now, when it does not say.
    pub(crate) fn at_ms(&self) -> i64 {
        self.internal
            .map_or_else(|| Utc::now().timestamp_millis(), |at| at.timestamp_millis())
    }
}

/// The mail's id: its `Message-ID`, or one of its place in the ED's mailbox `ed` when it has none.
pub(crate) fn mail_id(mail: &Mail, ed: &str, place: &Place) -> String {
    mail.message_id.clone().unwrap_or_else(|| {
        let domain = ed.rsplit_once('@').map_or(ed, |(_, domain)| domain);
        format!("{}.{}@{domain}", place.uid_validity, place.uid)
    })
}

/// `mail`, read from the ED's mailbox `ed` with the id `id`, as the skeleton takes it, in the
/// conversation it was `found` in: its notice when it has one, and how to answer it, unless its
/// notice says nothing goes to it. How many mails came before it changes nothing here (FINDINGS
/// A-549).
pub(crate) fn arrival(mail: Mail, ed: &str, id: &str, place: &Place, found: &Found) -> Arrival {
    let answer_to = mail.reply_address().address.clone();
    let notice = mail.notice(ed);
    let mut writer = Writer::person(&mail.writer.address);
    if let Some(name) = mail.writer.name.as_deref() {
        writer = writer.named(name);
    }
    let mut arrival = Arrival::new(
        writer,
        Conversation::channel(&found.key),
        id,
        &mail.text(found.remembered),
    );
    if let Some(at) = mail
        .at()
        .or_else(|| place.internal.map(|internal| utc(&internal)))
    {
        arrival = arrival.at(&at);
    }
    if notice.as_ref().is_none_or(Notice::answerable) {
        let params = serde_json::to_value(mail.reply_params(id, ed)).unwrap_or(Value::Null);
        arrival = arrival.reply(MAIL_REPLY, &answer_to).reply_params(params);
    }
    if let Some(notice) = &notice {
        if let Ok(value) = serde_json::to_value(notice) {
            arrival = arrival.data(NOTICE, value);
        }
    }
    for file in mail.files {
        arrival = arrival.file(File {
            name: file.name,
            mime: file.mime,
            bytes: file.bytes,
        });
    }
    arrival
}

/// The notice of a recipient the server refused at a send (§10): a bounce in the conversation `key`,
/// its writer the ED's own address, with no reply. `subject` is the mail's that did not reach it.
pub(crate) fn refused(
    ed: &str,
    key: &str,
    message_id: &str,
    subject: Option<&str>,
    refused: &Refused,
) -> Arrival {
    let mut text = String::new();
    if let Some(subject) = subject {
        text.push_str(&format!("Subject: {subject}\n"));
    }
    text.push_str(&format!(
        "To: {}\n\nThe mail server refused this recipient at the send: {}",
        refused.recipient, refused.reply
    ));
    let id = format!("{message_id}#refused:{}", refused.recipient);
    let notice = Notice::refused(&refused.recipient, &refused.reply);
    let mut arrival = Arrival::new(Writer::person(ed), Conversation::channel(key), &id, &text)
        .at(&utc(&Utc::now().fixed_offset()));
    if let Ok(value) = serde_json::to_value(notice) {
        arrival = arrival.data(NOTICE, value);
    }
    arrival
}

/// A time in UTC, as RFC 3339.
fn utc(at: &DateTime<FixedOffset>) -> String {
    at.with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use io_skeleton::serde_json::json;

    const ED: &str = "laura@lab.test";

    fn place() -> Place {
        Place {
            uid_validity: 7,
            uid: 31,
            internal: DateTime::parse_from_rfc3339("2026-12-05T14:00:00-03:00").ok(),
        }
    }

    fn read(raw: &str) -> Mail {
        io_email::read(raw.replace('\n', "\r\n").as_bytes()).unwrap()
    }

    /// The arrival of a mail placed by its root.
    fn arrived(mail: Mail) -> Arrival {
        let id = mail_id(&mail, ED, &place());
        let found = Found {
            key: mail.root().unwrap_or(&id).to_string(),
            remembered: false,
        };
        arrival(mail, ED, &id, &place(), &found)
    }

    #[test]
    fn a_mail_is_an_arrival_in_its_thread() {
        let mail = read(
            "From: Juan Perez <Juan@Example.com>\n\
             To: Laura <laura@lab.test>, ana@example.com\n\
             Subject: Re: Informe\n\
             Message-ID: <b2@example.com>\n\
             In-Reply-To: <a1@example.com>\n\
             References: <root@example.com> <a1@example.com>\n\
             Date: Sat, 5 Dec 2026 14:02:00 -0300\n\
             Content-Type: text/plain\n\
             \n\
             Hola Laura, va el informe.\n",
        );
        let made = arrived(mail);
        assert_eq!(made.id, "b2@example.com");
        assert_eq!(made.conversation, Conversation::channel("root@example.com"));
        assert_eq!(made.from.address, "juan@example.com");
        assert_eq!(made.at.as_deref(), Some("2026-12-05T17:02:00Z"));
        assert!(
            made.text.ends_with("Hola Laura, va el informe."),
            "{}",
            made.text
        );
        assert!(made.problem().is_none());
        let reply = made.reply.unwrap();
        assert_eq!(
            (reply.kind.as_str(), reply.address.as_str()),
            (MAIL_REPLY, "juan@example.com")
        );
        assert_eq!(reply.params["message_id"], "b2@example.com");
        assert_eq!(
            reply.params["references"],
            json!(["root@example.com", "a1@example.com"])
        );
        assert_eq!(reply.params["to"], json!([{"address": "ana@example.com"}]));
        assert!(made.data.is_empty());
    }

    #[test]
    fn a_mail_with_no_id_takes_one_of_the_mailbox() {
        let mail = read(
            "From: juan@example.com\n\
             To: laura@lab.test\n\
             Subject: Hola\n\
             \n\
             Sin id ni fecha.\n",
        );
        let made = arrived(mail);
        assert_eq!(made.id, "7.31@lab.test");
        assert_eq!(made.conversation, Conversation::channel("7.31@lab.test"));
        assert_eq!(made.at.as_deref(), Some("2026-12-05T17:00:00Z"));
    }

    #[test]
    fn a_notice_carries_no_reply_unless_a_copy() {
        let machine = read(
            "From: noreply@shop.example\n\
             To: laura@lab.test\n\
             Subject: Su pedido\n\
             Message-ID: <m1@shop.example>\n\
             \n\
             Pedido 42.\n",
        );
        let made = arrived(machine);
        assert!(made.reply.is_none());
        assert_eq!(made.data["notice"]["kind"], "machine");

        let copy = read(
            "From: juan@example.com\n\
             To: ana@example.com\n\
             Cc: laura@lab.test\n\
             Subject: Para Ana\n\
             Message-ID: <c1@example.com>\n\
             \n\
             Ana, mira esto.\n",
        );
        let made = arrived(copy);
        assert!(made.reply.is_some());
        assert_eq!(
            made.data["notice"],
            json!({"kind": "copy", "detail": {"place": "cc"}})
        );
    }

    #[test]
    fn a_refused_recipient_is_a_bounce_in_the_thread() {
        let notice = refused(
            ED,
            "root@example.com",
            "u1.2337ffbd@lab.test",
            Some("Re: Informe"),
            &Refused {
                recipient: "nadie@lab.test".to_string(),
                reply: "permanent error (550): 5.1.1 User unknown".to_string(),
            },
        );
        assert_eq!(notice.from.address, ED);
        assert_eq!(
            notice.conversation,
            Conversation::channel("root@example.com")
        );
        assert!(notice.reply.is_none());
        assert_eq!(
            notice.data["notice"],
            json!({"kind": "bounce", "detail": {
                "recipient": "nadie@lab.test", "at": "send",
                "reply": "permanent error (550): 5.1.1 User unknown"}})
        );
        assert_eq!(
            notice.text,
            "Subject: Re: Informe\nTo: nadie@lab.test\n\nThe mail server refused this recipient \
             at the send: permanent error (550): 5.1.1 User unknown"
        );
        assert!(notice.problem().is_none());
    }
}
