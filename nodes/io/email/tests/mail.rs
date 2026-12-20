//! The rules the gate cannot provoke easily (docs/io/io-email-imap-v1.md §7 to §11), on whole
//! mails: read, answered, and the answer read back.

use io_email::{
    answer, is_own, make_id, new_mail, read, Addr, Answer, Ed, File, Forwarded, NewMail, NewParams,
    Notice, Place, ReplyParams,
};
use mail_parser::{HeaderValue, MessageParser, MimeHeaders};

const ED: &str = "laura@lab.test";

fn mail(lines: &[&str]) -> Vec<u8> {
    lines.join("\r\n").into_bytes()
}

/// Juan's answer from Gmail to one of the ED's mails, with Ana in Cc.
fn juans_answer(eds_id: &str) -> Vec<u8> {
    let in_reply_to = format!("In-Reply-To: <{eds_id}>");
    let references = format!("References: <root-1@client.example> <{eds_id}>");
    mail(&[
        "From: =?UTF-8?Q?Juan_P=C3=A9rez?= <Juan@Client.Example>",
        "To: Laura <laura+ventas@lab.test>, pedro@client.example",
        "Cc: Ana <ana@client.example>",
        "Subject: Re: Informe",
        "Date: Sat, 05 Dec 2026 14:02:00 -0300",
        "Message-ID: <CAF-juan-1@mail.gmail.com>",
        &in_reply_to,
        &references,
        "MIME-Version: 1.0",
        "Content-Type: multipart/alternative; boundary=\"b1\"",
        "",
        "--b1",
        "Content-Type: text/plain; charset=\"UTF-8\"",
        "",
        "Dale, lo veo mañana.",
        "",
        "On Sat, Dec 5, 2026 at 1:00 PM Laura <laura@lab.test> wrote:",
        "> Te paso el informe.",
        "",
        "--b1",
        "Content-Type: text/html; charset=\"UTF-8\"",
        "",
        "<html><body><div>Dale, lo veo ma&ntilde;ana.</div></body></html>",
        "--b1--",
        "",
    ])
}

#[test]
fn a_mail_reads_into_its_thread_its_people_and_its_text() {
    let eds_id = make_id(ED);
    let mail = read(&juans_answer(&eds_id)).expect("a mail");
    assert_eq!(
        mail.writer,
        Addr::new("juan@client.example", Some("Juan Pérez"))
    );
    assert_eq!(mail.root(), Some("root-1@client.example"));
    assert_eq!(mail.at().as_deref(), Some("2026-12-05T17:02:00Z"));
    assert!(mail.carries_own(ED));
    // The ED is in To by its + form: no notice.
    assert_eq!(mail.notice(ED), None);
    let text = mail.text(true);
    assert!(
        text.starts_with(
            "Subject: Re: Informe\nFrom: Juan Pérez <juan@client.example>\n\
             To: Laura <laura+ventas@lab.test>, pedro@client.example\n\
             Cc: Ana <ana@client.example>\n\nDale, lo veo mañana."
        ),
        "{text}"
    );
    // The history the ED's memory holds is cut.
    assert!(!text.contains("Te paso el informe"), "{text}");
    assert!(mail.text(false).contains("Te paso el informe"));
    assert_eq!(
        mail.named(),
        [eds_id.clone(), "root-1@client.example".to_string()]
    );
    let params = mail.reply_params("CAF-juan-1@mail.gmail.com", ED);
    assert_eq!(
        params.references,
        vec!["root-1@client.example".to_string(), eds_id]
    );
    let to: Vec<&str> = params.to.iter().map(|p| p.address.as_str()).collect();
    assert_eq!(to, vec!["pedro@client.example"]);
    assert_eq!(params.cc[0].address, "ana@client.example");
}

#[test]
fn a_forward_keeps_what_it_forwards_whatever_the_ed_remembers() {
    let raw = mail(&[
        "From: juan@client.example",
        "To: laura@lab.test",
        "Subject: Fwd: Presupuesto",
        "Message-ID: <x1@client.example>",
        "References: <old@client.example>",
        "",
        "Te sumo a Laura, ¿lo podés ver?",
        "",
        "On Fri, Dec 4, 2026 at 9:00 AM Ana <ana@client.example> wrote:",
        "> El presupuesto es 10.",
    ]);
    let mail = read(&raw).expect("a mail");
    assert!(!mail.carries_own(ED));
    assert!(mail.forwards());
    assert!(mail.text(true).contains("> El presupuesto es 10."));
}

#[test]
fn a_mail_with_no_sender_is_not_read() {
    let no_address = mail(&["From: Undisclosed", "To: laura@lab.test", "", "x"]);
    assert_eq!(read(&no_address).err(), Some(io_email::NotRead::NoSender));
    let long = format!("From: {}@x.example", "a".repeat(260));
    let too_long = mail(&[&long, "To: laura@lab.test", "", "x"]);
    assert_eq!(read(&too_long).err(), Some(io_email::NotRead::NoSender));
}

#[test]
fn a_delivery_report_is_a_bounce_in_the_thread_of_the_mail_it_returns() {
    let eds_id = make_id(ED);
    let returned_id = format!("Message-ID: <{eds_id}>");
    let raw = mail(&[
        "Return-Path: <>",
        "From: Mail Delivery System <MAILER-DAEMON@lab.test>",
        "To: laura@lab.test",
        "Subject: Undelivered Mail Returned to Sender",
        "Message-ID: <report-1@lab.test>",
        "MIME-Version: 1.0",
        "Content-Type: multipart/report; report-type=delivery-status; boundary=\"r1\"",
        "",
        "--r1",
        "Content-Type: text/plain; charset=us-ascii",
        "",
        "I'm sorry to have to inform you that your message could not be delivered.",
        "",
        "--r1",
        "Content-Type: message/delivery-status",
        "",
        "Reporting-MTA: dns; mail.lab.test",
        "",
        "Final-Recipient: rfc822; nadie@lab.test",
        "Original-Recipient: rfc822;nadie@lab.test",
        "Action: failed",
        "Status: 5.1.1",
        "Diagnostic-Code: smtp; 550 5.1.1 <nadie@lab.test>: Recipient address rejected:",
        "    User unknown in virtual mailbox table",
        "",
        "--r1",
        "Content-Type: text/rfc822-headers",
        "",
        "From: Laura <laura@lab.test>",
        "To: nadie@lab.test",
        "Subject: Re: Informe",
        &returned_id,
        "References: <root-7@client.example> <x@client.example>",
        "",
        "--r1--",
        "",
    ]);
    let mail = read(&raw).expect("a mail");
    let report = mail.report.as_ref().expect("a delivery report");
    assert_eq!(report.failed_recipients, vec!["nadie@lab.test"]);
    assert_eq!(mail.root(), Some("root-7@client.example"));
    // What finds its conversation: the mail it returns first, then what that one names.
    assert_eq!(
        mail.named(),
        [
            eds_id,
            "x@client.example".to_string(),
            "root-7@client.example".to_string()
        ]
    );
    // Its machine parts are not the ED's files.
    assert!(mail.files.is_empty(), "{:?}", mail.files);
    let notice = mail.notice(ED).expect("a notice");
    assert!(!notice.answerable());
    assert_eq!(
        serde_json::to_value(&notice).unwrap(),
        serde_json::json!({"kind": "bounce", "detail": {
            "failed_recipients": ["nadie@lab.test"], "action": "failed", "status": "5.1.1"
        }})
    );
    // A recipient refused at the send, in ai.generic's shape (A-380).
    assert_eq!(
        serde_json::to_value(Notice::refused("Nadie@lab.test", "550 5.1.1 no such user")).unwrap(),
        serde_json::json!({"kind": "bounce", "detail": {
            "recipient": "nadie@lab.test", "at": "send", "reply": "550 5.1.1 no such user"
        }})
    );
}

#[test]
fn a_machines_mail_carries_every_mark_it_has() {
    let raw = mail(&[
        "Return-Path: <>",
        "From: Tienda <no-reply@shop.example>",
        "To: laura@lab.test",
        "Subject: Tu pedido",
        "Auto-Submitted: auto-generated",
        "Precedence: bulk",
        "List-Unsubscribe: <https://shop.example/u>",
        "",
        "Gracias por tu compra.",
    ]);
    let notice = read(&raw).expect("a mail").notice(ED);
    assert_eq!(
        serde_json::to_value(&notice).unwrap(),
        serde_json::json!({"kind": "machine", "detail": {"marks": [
            "auto-submitted: auto-generated", "precedence: bulk", "list-unsubscribe",
            "return-path: empty", "from: no-reply"
        ]}})
    );
}

#[test]
fn a_mail_the_ed_is_only_copied_on_is_a_copy() {
    let place = |from: &str, to: &str, cc: &str| {
        let raw = mail(&[from, to, cc, "Subject: x", "", "x"]);
        match read(&raw).expect("a mail").notice(ED) {
            Some(Notice::Copy(copied)) => Some(copied.place),
            None => None,
            other => panic!("{other:?}"),
        }
    };
    let juan = "From: juan@client.example";
    assert_eq!(
        place(juan, "To: ana@client.example", "Cc: laura@lab.test"),
        Some(Place::Cc)
    );
    assert_eq!(
        place(juan, "To: ventas@lab.test", "Cc: ana@client.example"),
        Some(Place::BccOrList)
    );
    assert_eq!(
        place(
            "From: Laura@lab.test",
            "To: laura@lab.test",
            "Cc: ana@client.example"
        ),
        Some(Place::FromSelf)
    );
    assert_eq!(
        place(juan, "To: LAURA@lab.test", "Cc: ana@client.example"),
        None
    );
}

/// FINDINGS A-456: two EDs in one mail do not answer each other.
#[test]
fn another_eds_answer_to_someone_else_is_a_copy() {
    let pedro = format!("Message-ID: <{}>", make_id("pedro@lab.test"));
    let anas = "<a1@client.example>".to_string();
    let lauras = format!("<{}>", make_id(ED));
    let place = |id: &str, answered: &[String]| {
        let mut lines = vec![
            "From: Pedro <pedro@lab.test>".to_string(),
            "To: ana@client.example, laura@lab.test".to_string(),
            "Subject: Re: Informe".to_string(),
            id.to_string(),
        ];
        lines.extend_from_slice(answered);
        lines.extend([String::new(), "Va el informe.".to_string()]);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        match read(&mail(&lines)).expect("a mail").notice(ED) {
            Some(Notice::Copy(copied)) => Some(copied.place),
            None => None,
            other => panic!("{other:?}"),
        }
    };
    let reply_to = |id: &str| [format!("In-Reply-To: {id}"), format!("References: {id}")];
    assert_eq!(place(&pedro, &reply_to(&anas)), Some(Place::EdAnswer));
    let references = [format!("References: {lauras} {anas}")];
    assert_eq!(place(&pedro, &references), Some(Place::EdAnswer));
    // What answers Laura, or opens a thread with her, is hers to answer: a new mail Pedro writes
    // first names his conversation's root alone (FINDINGS A-474).
    assert_eq!(place(&pedro, &reply_to(&lauras)), None);
    assert_eq!(place(&pedro, &[]), None);
    let pedros = format!("<{}>", make_id("pedro@lab.test"));
    assert_eq!(place(&pedro, &[format!("References: {pedros}")]), None);
    // So is the one he writes after it, before she answers.
    assert_eq!(place(&pedro, &reply_to(&pedros)), None);
    // A person's answer is never one, whoever else it answers.
    assert_eq!(place("Message-ID: <p1@lab.test>", &reply_to(&anas)), None);
}

#[test]
fn a_mails_files_leave_out_small_inline_images_and_take_an_attached_mail() {
    let small = "iVBORw0KGgo=";
    let big = "A".repeat(48 * 1024);
    let raw = mail(&[
        "From: juan@client.example",
        "To: laura@lab.test",
        "Subject: Archivos",
        "Content-Type: multipart/mixed; boundary=\"m1\"",
        "",
        "--m1",
        "Content-Type: multipart/related; boundary=\"m2\"",
        "",
        "--m2",
        "Content-Type: text/html; charset=utf-8",
        "",
        "<p>Mirá <img src=\"cid:logo\"> y <img src=\"cid:shot\"></p>",
        "--m2",
        "Content-Type: image/png; name=\"logo.png\"",
        "Content-Disposition: inline; filename=\"logo.png\"",
        "Content-ID: <logo>",
        "Content-Transfer-Encoding: base64",
        "",
        small,
        "--m2",
        "Content-Type: image/png; name=\"shot.png\"",
        "Content-Disposition: inline; filename=\"shot.png\"",
        "Content-ID: <shot>",
        "Content-Transfer-Encoding: base64",
        "",
        &big,
        "--m2--",
        "--m1",
        "Content-Type: application/pdf; name=\"informe.pdf\"",
        "Content-Disposition: attachment; filename=\"informe.pdf\"",
        "Content-Transfer-Encoding: base64",
        "",
        "JVBERi0xLjQK",
        "--m1",
        "Content-Type: message/rfc822",
        "",
        "From: ana@client.example",
        "Subject: Presupuesto 3/2026",
        "",
        "El presupuesto.",
        "--m1--",
        "",
    ]);
    let mail = read(&raw).expect("a mail");
    let names: Vec<&str> = mail.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["shot.png", "informe.pdf", "Presupuesto 3_2026.eml"]
    );
    // An HTML-only mail reads as text.
    assert!(mail.body.contains("Mirá"), "{}", mail.body);
}

fn header<'a>(message: &'a mail_parser::Message, name: &'static str) -> &'a str {
    message.header_raw(name).map(str::trim).unwrap_or_default()
}

#[test]
fn an_answer_writes_to_all_but_the_ed_in_its_thread_with_the_quote() {
    let eds_id = make_id(ED);
    let original = read(&juans_answer(&eds_id)).expect("a mail");
    let params = original.reply_params("CAF-juan-1@mail.gmail.com", ED);
    let files = [File {
        name: "logo.png".to_string(),
        mime: Some("image/png".to_string()),
        bytes: vec![137, 80, 78, 71],
    }];
    let built = answer(&Answer {
        ed: Ed {
            address: ED,
            name: Some("Laura Gómez"),
        },
        to: &original.reply_address().address,
        params: &params,
        text: "Subject: Otro asunto\n\nGracias **Juan**.\n\n![logo](logo.png)",
        files: &files,
        quote: Some(&original),
        notice: false,
        forwarded: None,
        cc: &[],
    });
    assert!(is_own(&built.message_id, ED));
    assert_eq!(
        built.recipients,
        vec![
            "juan@client.example",
            "pedro@client.example",
            "ana@client.example"
        ]
    );
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    // A mail's lines end in CRLF.
    let raw = String::from_utf8(built.raw.clone()).expect("utf-8");
    assert!(!raw.replace("\r\n", "").contains('\n'));

    let message = MessageParser::default()
        .parse(&built.raw)
        .expect("the answer");
    let from = message.from().and_then(|from| from.first()).expect("From");
    assert_eq!(from.name(), Some("Laura Gómez"));
    assert_eq!(from.address(), Some(ED));
    assert_eq!(message.subject(), Some("Re: Informe"));
    assert_eq!(message.message_id(), Some(built.message_id.as_str()));
    assert_eq!(
        message.in_reply_to(),
        &HeaderValue::Text("CAF-juan-1@mail.gmail.com".into())
    );
    let references = io_email_references(&message);
    assert_eq!(
        references,
        vec![
            "root-1@client.example",
            eds_id.as_str(),
            "CAF-juan-1@mail.gmail.com"
        ]
    );
    assert_eq!(header(&message, "Auto-Submitted"), "");
    let text = message
        .body_text(0)
        .expect("a text part")
        .replace("\r\n", "\n");
    assert!(text.starts_with("Gracias **Juan**."), "{text}");
    assert!(
        text.contains(
            "Juan Pérez <juan@client.example> · 2026-12-05 14:02 -0300\n> Dale, lo veo mañana."
        ),
        "{text}"
    );
    let html = message.body_html(0).expect("an HTML part");
    assert!(html.contains("<strong>Juan</strong>"), "{html}");
    assert!(html.contains("src=\"cid:logo.png\""), "{html}");
    assert!(html.contains("<blockquote"), "{html}");
    // The image goes inside the mail, not attached.
    let logo = message
        .parts
        .iter()
        .find(|part| part.content_id() == Some("logo.png"))
        .expect("the image");
    assert_eq!(logo.contents(), files[0].bytes.as_slice());
    assert_eq!(message.attachments().count(), 1);
    assert!(message.attachments().all(|part| part
        .content_disposition()
        .is_some_and(|d| d.ctype() == "inline")));
}

fn io_email_references<'a>(message: &'a mail_parser::Message) -> Vec<&'a str> {
    match message.references() {
        HeaderValue::Text(id) => vec![id.as_ref()],
        HeaderValue::TextList(ids) => ids.iter().map(|id| id.as_ref()).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn past_50_people_an_answer_goes_to_its_writer_alone_and_a_notice_always_does() {
    let mut cc: Vec<String> = (1..=50).map(|n| format!("p{n}@client.example")).collect();
    cc.push(ED.to_string());
    let cc_line = format!("Cc: {}", cc.join(", "));
    let raw = mail(&[
        "From: juan@client.example",
        "To: laura@lab.test",
        &cc_line,
        "Subject: Todos",
        "Message-ID: <many@client.example>",
        "",
        "Hola a todos.",
    ]);
    let original = read(&raw).expect("a mail");
    let params = original.reply_params("many@client.example", ED);
    assert_eq!(params.cc.len(), 50, "the ED is not kept");
    let ed = Ed {
        address: ED,
        name: None,
    };
    let reply = |notice: bool| {
        answer(&Answer {
            ed,
            to: "juan@client.example",
            params: &params,
            text: "Recibido.",
            files: &[],
            quote: Some(&original),
            notice,
            forwarded: None,
            cc: &[],
        })
    };
    let built = reply(false);
    assert_eq!(built.recipients, vec!["juan@client.example"]);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);

    let notice = reply(true);
    assert_eq!(notice.recipients, vec!["juan@client.example"]);
    let message = MessageParser::default()
        .parse(&notice.raw)
        .expect("the notice");
    assert_eq!(header(&message, "Auto-Submitted"), "auto-replied");
    assert!(!message
        .body_text(0)
        .unwrap_or_default()
        .contains("Hola a todos"));
}

#[test]
fn a_new_mail_starts_its_conversation_and_the_next_one_answers_it() {
    let params = NewParams::open(ED);
    assert!(is_own(&params.root, ED));
    let ed = Ed {
        address: ED,
        name: Some("Laura"),
    };
    let built = new_mail(&NewMail {
        ed,
        to: "Juan@Client.Example",
        params: &params,
        text: "Subject: Recordatorio\n\nHola Juan, te recuerdo la reunión.",
        files: &[],
        first: true,
        forwarded: None,
        cc: &[],
    });
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.recipients, vec!["juan@client.example"]);
    let message = MessageParser::default()
        .parse(&built.raw)
        .expect("the mail");
    assert_eq!(message.subject(), Some("Recordatorio"));
    // The conversation's root is its first mail's own id.
    assert_eq!(built.message_id, params.root);
    assert!(io_email_references(&message).is_empty());
    assert_eq!(message.in_reply_to(), &HeaderValue::Empty);
    assert_eq!(
        message.body_text(0).as_deref().map(str::trim),
        Some("Hola Juan, te recuerdo la reunión.")
    );
    // The next mail of the conversation, before Juan answers, goes as an answer to it.
    let next = answer(&Answer {
        ed,
        to: "juan@client.example",
        params: &built.follow,
        text: "Asunto: Otra cosa\n\n¿Pudiste verlo?",
        files: &[],
        quote: None,
        notice: false,
        forwarded: None,
        cc: &[],
    });
    let message = MessageParser::default().parse(&next.raw).expect("the mail");
    assert_eq!(message.subject(), Some("Re: Recordatorio"));
    assert_eq!(
        message.in_reply_to(),
        &HeaderValue::Text(params.root.as_str().into())
    );
    assert_eq!(io_email_references(&message), vec![params.root.as_str()]);
    assert_eq!(next.recipients, vec!["juan@client.example"]);
    let text = message.body_text(0).unwrap_or_default();
    assert_eq!(text.trim(), "¿Pudiste verlo?");
    // And the one after it names both.
    assert_eq!(next.follow.references, vec![params.root.clone()]);
    assert_eq!(next.follow.message_id, next.message_id);

    // Whether it is the first is not known: an id of its own, and the root named.
    let without = new_mail(&NewMail {
        ed,
        to: "juan@client.example",
        params: &params,
        text: "Hola Juan, te recuerdo la reunión del lunes a las 10 en la oficina de la calle Florida.",
        files: &[],
        first: false,
        forwarded: None,
        cc: &[],
    });
    assert_ne!(without.message_id, params.root);
    assert_eq!(without.warnings.len(), 1);
    let message = MessageParser::default()
        .parse(&without.raw)
        .expect("the mail");
    assert_eq!(message.subject().map(|s| s.chars().count()), Some(78));
    assert_eq!(io_email_references(&message), vec![params.root.as_str()]);
}

/// docs/io/io-email-threads-v1.md §4.3: a later mail of a conversation answers its last one, whoever
/// wrote it, and goes to all its people.
#[test]
fn a_later_mail_goes_to_the_people_of_the_mail_it_answers() {
    let raw = mail(&[
        "From: Ana <ana@client.example>",
        "To: laura@lab.test, Juan Pérez <juan@client.example>",
        "Cc: pedro@client.example",
        "Subject: Re: Recordatorio",
        "Message-ID: <a1@client.example>",
        "References: <k@lab.test>",
        "",
        "Yo también voy.",
    ]);
    let anas = read(&raw).expect("a mail");
    let built = answer(&Answer {
        ed: Ed {
            address: ED,
            name: None,
        },
        to: "juan@client.example",
        params: &anas.follow_params("a1@client.example", ED),
        text: "Gracias a los dos.",
        files: &[],
        quote: None,
        notice: false,
        forwarded: None,
        cc: &[],
    });
    assert_eq!(
        built.recipients,
        vec![
            "juan@client.example",
            "ana@client.example",
            "pedro@client.example"
        ]
    );
    assert_eq!(
        built.follow.to[0],
        Addr::new("juan@client.example", Some("Juan Pérez"))
    );
    assert_eq!(built.follow.references, ["k@lab.test", "a1@client.example"]);
}

/// docs/digital-executive-v1-cases.md §3.3: a new mail's `Subject:` line is its first line, as an
/// answer's (B5.3); one further down is the text's, and the first line is the subject.
#[test]
fn a_new_mails_subject_line_is_its_first_line_only() {
    let params = NewParams::open(ED);
    let built = new_mail(&NewMail {
        ed: Ed {
            address: ED,
            name: Some("Laura"),
        },
        to: "ana@papelera.example",
        params: &params,
        text: "Hola Ana,\nSubject: Factura BB4EF\n\n¿me mandás la factura BB4EF firmada?",
        files: &[],
        first: true,
        forwarded: None,
        cc: &[],
    });
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    assert!(
        built.warnings[0].contains("gives no subject on a 'Subject:' line"),
        "{:?}",
        built.warnings
    );
    let message = MessageParser::default()
        .parse(&built.raw)
        .expect("the mail");
    assert_eq!(message.subject(), Some("Hola Ana,"));
    let body = message.body_text(0).expect("its text");
    assert!(body.contains("Subject: Factura BB4EF"), "{body}");
}

/// Juan's mail with a PDF, as the mailbox has it: forwarded whole.
fn juans_mail_with_a_pdf() -> Vec<u8> {
    mail(&[
        "From: =?UTF-8?Q?Juan_P=C3=A9rez?= <juan@client.example>",
        "To: Laura <laura@lab.test>",
        "Cc: Ana <ana@client.example>",
        "Subject: Fw: Pedido 1BFDF",
        "Date: Fri, 11 Dec 2026 10:30:00 -0300",
        "Message-ID: <CAF-juan-9@mail.gmail.com>",
        "MIME-Version: 1.0",
        "Content-Type: multipart/mixed; boundary=\"m1\"",
        "",
        "--m1",
        "Content-Type: text/plain; charset=\"UTF-8\"",
        "",
        "Laura, reenviale esto a Carlos.",
        "",
        "On Wed, Dec 10, 2026 at 9:00 AM Ventas <ventas@papelera.example> wrote:",
        "> El pedido 1BFDF sale el viernes.",
        "",
        "--m1",
        "Content-Type: application/pdf; name=\"pedido.pdf\"",
        "Content-Disposition: attachment; filename=\"pedido.pdf\"",
        "Content-Transfer-Encoding: base64",
        "",
        "JVBERi0xLjQgcGVkaWRv",
        "--m1--",
        "",
    ])
}

/// docs/digital-executive-v1-forwards.md §4: a forward to someone new is a new mail, `Fwd: ` and the
/// forwarded subject, the ED's text, then Gmail's block and the forwarded mail whole, history and
/// all, its PDF beside the ED's files.
#[test]
fn a_forward_to_someone_new_carries_the_mail_whole_with_its_files() {
    let original = read(&juans_mail_with_a_pdf()).expect("a mail");
    let forwarded = Forwarded::of_mail(original);
    let params = NewParams::open(ED);
    let ed = Ed {
        address: ED,
        name: Some("Laura"),
    };
    let own = [File {
        name: "foto.jpg".to_string(),
        mime: Some("image/jpeg".to_string()),
        bytes: vec![255, 216, 255, 224],
    }];
    let built = new_mail(&NewMail {
        ed,
        to: "carlos@acme.example",
        params: &params,
        text: "Carlos, te reenvío lo que mandó Juan.",
        files: &own,
        first: true,
        forwarded: Some(&forwarded),
        cc: &[],
    });
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.recipients, vec!["carlos@acme.example"]);
    let message = MessageParser::default()
        .parse(&built.raw)
        .expect("the forward");
    assert_eq!(message.subject(), Some("Fwd: Pedido 1BFDF"));
    let text = message
        .body_text(0)
        .expect("a text part")
        .replace("\r\n", "\n");
    assert!(
        text.starts_with("Carlos, te reenvío lo que mandó Juan."),
        "{text}"
    );
    assert!(
        text.contains(
            "---------- Forwarded message ---------\nFrom: Juan Pérez <juan@client.example>\n\
             Date: Fri, 11 Dec 2026 10:30:00 -0300\nSubject: Fw: Pedido 1BFDF\n\
             To: Laura <laura@lab.test>\nCc: Ana <ana@client.example>\n\n\
             Laura, reenviale esto a Carlos."
        ),
        "{text}"
    );
    assert!(
        text.contains("> El pedido 1BFDF sale el viernes."),
        "never cut: {text}"
    );
    let html = message.body_html(0).expect("an HTML part");
    assert!(
        html.contains("---------- Forwarded message ---------"),
        "{html}"
    );
    let names: Vec<String> = message
        .attachments()
        .filter_map(|part| part.attachment_name().map(str::to_string))
        .collect();
    assert_eq!(names, vec!["foto.jpg", "pedido.pdf"]);
    let pdf = message
        .attachments()
        .find(|part| part.attachment_name() == Some("pedido.pdf"))
        .expect("the PDF");
    assert!(pdf.contents().starts_with(b"%PDF-1.4"));

    // A `Subject:` line of the ED's is left out: a forward's subject is always `Fwd: ` and the
    // forwarded mail's (A-488).
    let named = new_mail(&NewMail {
        ed,
        to: "carlos@acme.example",
        params: &NewParams::open(ED),
        text: "Subject: Pedido 1BFDF\n\nCarlos, va lo de Juan.",
        files: &[],
        first: true,
        forwarded: Some(&forwarded),
        cc: &[],
    });
    assert_eq!(named.warnings.len(), 1, "{:?}", named.warnings);
    let message = MessageParser::default()
        .parse(&named.raw)
        .expect("the mail");
    assert_eq!(message.subject(), Some("Fwd: Pedido 1BFDF"));
    let text = message
        .body_text(0)
        .expect("a text part")
        .replace("\r\n", "\n");
    assert!(text.starts_with("Carlos, va lo de Juan."), "{text}");

    // A message of another channel has no subject: the ED's line, after `Fwd: `.
    let chat = Forwarded::of_text(
        "Carlos Medina (whatsapp)".to_string(),
        Some("Fri, 11 Dec 2026 13:30:00 +0000".to_string()),
        "Ya firmé el remito.",
        false,
        Vec::new(),
    );
    let from_chat = new_mail(&NewMail {
        ed,
        to: "juan@client.example",
        params: &NewParams::open(ED),
        text: "Subject: Remito firmado\n\nJuan, Carlos firmó el remito.",
        files: &[],
        first: true,
        forwarded: Some(&chat),
        cc: &[],
    });
    assert!(from_chat.warnings.is_empty(), "{:?}", from_chat.warnings);
    let message = MessageParser::default()
        .parse(&from_chat.raw)
        .expect("the mail");
    assert_eq!(message.subject(), Some("Fwd: Remito firmado"));
}

/// docs/digital-executive-v1-forwards.md §4: to someone of a case, a mail of their conversation,
/// `Re: ` and its subject, with the forwarded message in the quote's place.
#[test]
fn a_forward_in_a_conversation_answers_it_with_the_message_below() {
    let eds_id = make_id(ED);
    let original = read(&juans_answer(&eds_id)).expect("a mail");
    let params = original.reply_params("CAF-juan-1@mail.gmail.com", ED);
    // A message of another channel, as the ED got it.
    let forwarded = Forwarded::of_text(
        "Carlos Medina (whatsapp)".to_string(),
        Some("Fri, 11 Dec 2026 13:30:00 +0000".to_string()),
        "Ya firmé el remito.",
        false,
        vec![File {
            name: "remito.pdf".to_string(),
            mime: Some("application/pdf".to_string()),
            bytes: b"%PDF-1.4 remito".to_vec(),
        }],
    );
    let built = answer(&Answer {
        ed: Ed {
            address: ED,
            name: None,
        },
        to: &original.reply_address().address,
        params: &params,
        text: "Juan, Carlos mandó el remito firmado.",
        files: &[],
        quote: Some(&original),
        notice: false,
        forwarded: Some(&forwarded),
        cc: &[],
    });
    let message = MessageParser::default()
        .parse(&built.raw)
        .expect("the answer");
    assert_eq!(message.subject(), Some("Re: Informe"));
    let text = message
        .body_text(0)
        .expect("a text part")
        .replace("\r\n", "\n");
    assert!(
        text.contains(
            "---------- Forwarded message ---------\nFrom: Carlos Medina (whatsapp)\nDate: Fri, \
             11 Dec 2026 13:30:00 +0000\n\nYa firmé el remito."
        ),
        "{text}"
    );
    assert!(!text.contains("Dale, lo veo mañana."), "no quote: {text}");
    assert_eq!(message.attachments().count(), 1);
}

/// A mail's text as the IO writes it for the ED gives the forward its subject and people, its
/// writer too, when the mailbox no longer has the mail.
#[test]
fn a_mails_text_gives_the_forward_its_subject_and_people() {
    let text = "Subject: Pedido 1BFDF\nFrom: Juan <juan@client.example>\nTo: laura@lab.test\n\n\
                Laura, reenviale esto a Carlos.";
    // The message names its writer by name alone; the mail's own header holds the address.
    let forwarded = Forwarded::of_text("Juan".to_string(), None, text, true, Vec::new());
    assert_eq!(forwarded.from, "Juan <juan@client.example>");
    assert_eq!(forwarded.subject.as_deref(), Some("Pedido 1BFDF"));
    assert_eq!(forwarded.to.as_deref(), Some("laura@lab.test"));
    assert_eq!(forwarded.cc, None);
    assert_eq!(forwarded.body, "Laura, reenviale esto a Carlos.");
    // Not a mail's head: the text whole.
    let chat = Forwarded::of_text(
        "x".to_string(),
        None,
        "Hola: qué tal\n\nbien",
        true,
        Vec::new(),
    );
    assert_eq!(chat.body, "Hola: qué tal\n\nbien");
    assert_eq!(chat.subject, None);
}

/// The addresses of a mail's people, in order.
fn addresses(people: &[Addr]) -> Vec<&str> {
    people
        .iter()
        .map(|person| person.address.as_str())
        .collect()
}

/// docs/digital-executive-v1-layer-3.md, step 3: the people the ED asks to copy go in `Cc` after the
/// reply-all's, each once, never the ED nor someone in `To`; one that is not a mail address is left
/// out, with a warning; the skeleton's notice copies no one.
#[test]
fn an_answer_copies_whom_the_ed_asks_for() {
    let original = read(&juans_answer(&make_id(ED))).expect("a mail");
    let params = original.reply_params("CAF-juan-1@mail.gmail.com", ED);
    let asked = [
        Addr::new("Sur@Lab.Test", Some("Laura Sur")),
        Addr::new("ana@client.example", None),
        Addr::new("pedro@client.example", None),
        Addr::new("laura+ventas@lab.test", None),
        Addr::new("sur", None),
    ];
    let reply = |notice: bool| {
        answer(&Answer {
            ed: Ed {
                address: ED,
                name: None,
            },
            to: &original.reply_address().address,
            params: &params,
            text: "Juan, te presento a Laura Sur, que lleva los pedidos.",
            files: &[],
            quote: None,
            notice,
            forwarded: None,
            cc: &asked,
        })
    };
    let built = reply(false);
    assert_eq!(
        built.recipients,
        [
            "juan@client.example",
            "pedro@client.example",
            "ana@client.example",
            "sur@lab.test"
        ]
    );
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    assert!(
        built.warnings[0].contains("'sur' is not a mail address"),
        "{:?}",
        built.warnings
    );
    assert_eq!(
        built.follow.cc.last(),
        Some(&Addr::new("sur@lab.test", Some("Laura Sur")))
    );
    let sent = read(&built.raw).expect("the answer");
    assert_eq!(
        addresses(&sent.to),
        ["juan@client.example", "pedro@client.example"]
    );
    assert_eq!(addresses(&sent.cc), ["ana@client.example", "sur@lab.test"]);
    assert_eq!(reply(true).recipients, ["juan@client.example"]);
}

/// The same on a new mail: the people the ED asks to copy go in its `Cc`, never the ED nor the
/// person it goes to.
#[test]
fn a_new_mail_copies_whom_the_ed_asks_for() {
    let params = NewParams::open(ED);
    let asked = [
        Addr::new("sur@lab.test", Some("Laura Sur")),
        Addr::new("Juan@Client.Example", None),
        Addr::new("LAURA@lab.test", None),
    ];
    let built = new_mail(&NewMail {
        ed: Ed {
            address: ED,
            name: Some("Laura"),
        },
        to: "juan@client.example",
        params: &params,
        text: "Subject: Su pedido\n\nJuan, te presento a Laura Sur.",
        files: &[],
        first: true,
        forwarded: None,
        cc: &asked,
    });
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.recipients, ["juan@client.example", "sur@lab.test"]);
    assert_eq!(
        built.follow.cc,
        [Addr::new("sur@lab.test", Some("Laura Sur"))]
    );
    let sent = read(&built.raw).expect("the mail");
    assert_eq!(addresses(&sent.to), ["juan@client.example"]);
    assert_eq!(addresses(&sent.cc), ["sur@lab.test"]);
}

/// docs/digital-executive-v1-layer-3.md, step 3: a mail the ED was only copied on, here by a `+`
/// form, is answered to its writer alone, with its `To` and `Cc` in `Cc`, never the ED: the ED that
/// passed it the case, in `To`, gets the answer in copy and stays silent. The mark travels in the
/// reply's params; a mail that names the ED in `To` carries none.
#[test]
fn the_answer_to_a_mail_the_ed_was_copied_on_goes_to_its_writer_with_the_rest_in_cc() {
    let raw = mail(&[
        "From: Juan <juan@client.example>",
        "To: Laura Gate <gate@lab.test>",
        "Cc: Laura <Laura+Ventas@lab.test>, ana@client.example",
        "Subject: Re: Presupuesto",
        "Message-ID: <CAF-juan-2@mail.gmail.com>",
        "",
        "Dale, ¿me mandan el presupuesto?",
    ]);
    let original = read(&raw).expect("a mail");
    assert!(matches!(
        original.notice(ED),
        Some(Notice::Copy(copied)) if copied.place == Place::Cc
    ));
    let params = original.reply_params("CAF-juan-2@mail.gmail.com", ED);
    assert!(params.copied);
    let value = serde_json::to_value(&params).expect("the params");
    assert_eq!(value["copied"], true);
    assert_eq!(
        serde_json::from_value::<ReplyParams>(value).expect("read back"),
        params
    );
    let built = answer(&Answer {
        ed: Ed {
            address: ED,
            name: None,
        },
        to: &original.reply_address().address,
        params: &params,
        text: "Juan, te paso el presupuesto.",
        files: &[],
        quote: None,
        notice: false,
        forwarded: None,
        cc: &[],
    });
    let sent = read(&built.raw).expect("the answer");
    assert_eq!(addresses(&sent.to), ["juan@client.example"]);
    assert_eq!(addresses(&sent.cc), ["gate@lab.test", "ana@client.example"]);
    assert_eq!(
        built.recipients,
        ["juan@client.example", "gate@lab.test", "ana@client.example"]
    );
    assert!(!built.follow.copied);

    let written = read(&juans_answer(&make_id(ED)))
        .expect("a mail")
        .reply_params("CAF-juan-1@mail.gmail.com", ED);
    assert!(!written.copied, "the ED is in To");
    let value = serde_json::to_value(&written).expect("the params");
    assert_eq!(value.get("copied"), None);
}
