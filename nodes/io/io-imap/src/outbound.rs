//! The AI's reply as a mail (docs/digital-executive-v1-stage-4.md §3.5): the reply carries back
//! the `reply_target` the mail's message had (`meta.context.io.reply_target`, kind `mail_reply`),
//! so the node keeps no state; its text is the ED's markdown. The reply is built with io-mail,
//! from the ED's name and address, the previous mail quoted below; once sent, each recipient
//! counts an answer in the loop bound, and each recipient the server refused at the send is told
//! to the conscious as a `bounce` notice (FINDINGS A-380).

use std::time::Instant;

use fluxbee_sdk::blob::BlobToolkit;
use fluxbee_sdk::protocol::Message;
use io_common::identity::ResolveOrCreateInput;
use io_common::reliability::dedup_key;
use io_common::text_v1_blob::{build_text_v1_inbound_payload, IoTextBlobConfig};
use io_mail::content::refusal_content;
use io_mail::context::{
    mail_io_context, mail_people, refusal_notice, MailContextFacts, MailReplyTarget,
};
use io_mail::loop_bound::LoopBound;
use io_mail::reply::{build_reply, new_message_id, BuiltReply, ReplyDraft, ReplyError, ReplyQuote};
use io_mail::thread::{thread_id, thread_root};
use io_mail::{parse_mail, NoticeKind, MAIL_CHANNEL};
use serde_json::json;

use crate::inbound::{finish_mail_message, InboundMail, People};

/// What becomes of a message the node is to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyPlan {
    /// A mail to send: its target, and the ED's markdown.
    Send {
        target: MailReplyTarget,
        markdown: String,
        /// Attachments the reply carries, which are not sent (sending them is left for later,
        /// §11).
        attachments_left: usize,
    },
    /// Nothing to send, and why.
    Drop { reason: String },
}

/// The plan for `message`, whose text (resolved from its text/v1 payload) is `text` and which
/// carries `attachments` attachments.
pub fn plan_reply(message: &Message, text: &str, attachments: usize) -> ReplyPlan {
    let Some(target) = message
        .meta
        .context
        .as_ref()
        .and_then(MailReplyTarget::from_meta_context)
    else {
        return ReplyPlan::Drop {
            reason: "it carries no mail_reply reply target (meta.context.io.reply_target)"
                .to_string(),
        };
    };
    if text.trim().is_empty() {
        return ReplyPlan::Drop {
            reason: if attachments > 0 {
                "it carries attachments and no text; sending attachments is left for later"
                    .to_string()
            } else {
                "its text is empty".to_string()
            },
        };
    }
    ReplyPlan::Send {
        target,
        markdown: text.to_string(),
        attachments_left: attachments,
    }
}

/// The reply as bytes: from `from_name` and `mailbox`, to `target`, the markdown as its body,
/// `quote` below it, dated `now_secs`, with a new Message-ID on the mailbox's domain.
pub fn compose(
    mailbox: &str,
    from_name: Option<&str>,
    target: &MailReplyTarget,
    markdown: &str,
    quote: Option<&ReplyQuote>,
    now_secs: i64,
) -> Result<BuiltReply, ReplyError> {
    let message_id = new_message_id(mailbox);
    build_reply(&ReplyDraft {
        from_name,
        from_address: mailbox,
        target,
        markdown,
        quote,
        date: now_secs,
        message_id: &message_id,
    })
}

/// An answer counted for each recipient of the reply, in its thread (the mailbox's, with the
/// target's root), at `now`.
pub fn record_answers(
    loop_bound: &mut LoopBound,
    mailbox: &str,
    target: &MailReplyTarget,
    recipients: &[String],
    now: Instant,
) {
    let thread = thread_id(mailbox, &target.thread_root());
    for recipient in recipients {
        loop_bound.record_answer(&thread, recipient, now);
    }
}

/// The messages that tell the conscious of the reply's recipients the server refused at the send
/// (FINDINGS A-380): one for each of `refused` (a recipient and the server's reply), in its order,
/// each built for io-common's inbound processor as a received mail's message is
/// (`crate::inbound::map_mail`):
/// - **its context** has a received mail's shape, the reply's own (`mail_io_context` of `built`,
///   the mail that was sent: its thread, subject, Message-ID, date and people), with a `bounce`
///   notice as a delivery report has ([`refusal_notice`]: the recipient, the server's reply and
///   `at: "send"`) and no `reply_target`, so it is kept and never answered;
/// - **its text** names the recipient and the server's reply ([`refusal_content`]);
/// - **its writer** is the IO itself (`io_ilk`, the processor's override: nothing is looked up and
///   nobody provisioned), since the IO writes its text;
/// - **its dedup key** is its own: the reply that was sent and the recipient, so a refusal is told
///   once.
pub fn refusal_notices(
    built: &BuiltReply,
    refused: &[(String, String)],
    mailbox: &str,
    io_ilk: &str,
    people: &People<'_>,
    blob: &BlobToolkit,
    bounds: &IoTextBlobConfig,
) -> Result<Vec<InboundMail>, String> {
    if refused.is_empty() {
        return Ok(Vec::new());
    }
    let sent = parse_mail(&built.raw)
        .ok_or_else(|| "the reply that was sent does not read as a mail".to_string())?;
    let thread_id = thread_id(mailbox, &thread_root(&sent));
    let (to, cc) = mail_people(&sent, &|address| people.name_of(address));
    let mailbox_key = mailbox.to_ascii_lowercase();
    refused
        .iter()
        .map(|(recipient, reply)| {
            let payload = build_text_v1_inbound_payload(
                blob,
                bounds,
                &refusal_content(recipient, reply),
                Vec::new(),
            )
            .map_err(|error| error.to_string())?;
            let io = mail_io_context(
                &sent,
                &MailContextFacts {
                    mailbox: mailbox.to_string(),
                    thread_id: thread_id.clone(),
                    // Read from identity once the processor named the ED (`finish_refusal`).
                    sender_is_ed: false,
                    to: to.clone(),
                    cc: cc.clone(),
                    notice: Some(refusal_notice(recipient, reply)),
                    reply_target: None,
                },
            );
            Ok(InboundMail {
                identity_input: ResolveOrCreateInput {
                    channel: MAIL_CHANNEL.to_string(),
                    external_id: mailbox_key.clone(),
                    src_ilk_override: Some(io_ilk.to_string()),
                    // The processor fills in the node's own tenant.
                    tenant_id: None,
                    tenant_hint: None,
                    attributes: json!({}),
                    ilk_type: None,
                },
                dedup_key: dedup_key(
                    MAIL_CHANNEL,
                    &mailbox_key,
                    &format!("refused:{}:{recipient}", built.message_id),
                ),
                meta_context: json!({"io": io}),
                payload,
                notice: Some(NoticeKind::Bounce),
                thread_id: thread_id.clone(),
                skipped: Vec::new(),
            })
        })
        .collect()
}

/// A refusal's message the processor built, finished as a received mail's is
/// (`crate::inbound::finish_message`), but the sender its context names is the ED whose reply was
/// refused: the message's `dst_ilk`, the person the node carries.
pub fn finish_refusal(message: &mut Message, mailbox: &str, people: &People<'_>) {
    let ed = message.meta.dst_ilk.clone();
    finish_mail_message(message, mailbox, people, ed.as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbound::tests::{blob, processor, Region, CONSCIOUS, ED, IO_ILK, MAILBOX, TENANT};
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use io_common::inbound::{InboundOutcome, InboundProcessor};
    use io_mail::loop_bound::LoopBoundConfig;

    fn reply(context: serde_json::Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-conscious".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast("uuid-io".to_string()),
                ttl: 16,
                trace_id: "trace-1".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                context: Some(context),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "Yes, **ready**."}),
        }
    }

    fn target() -> MailReplyTarget {
        MailReplyTarget {
            message_id: "<abc@lab.test>".to_string(),
            references: vec!["<root@lab.test>".to_string()],
            to: vec!["juan@lab.test".to_string()],
            cc: vec!["ana@lab.test".to_string(), "laura@lab.test".to_string()],
            subject: "Re: March delivery".to_string(),
        }
    }

    #[test]
    fn a_reply_with_its_target_is_sent_and_one_without_is_dropped() {
        let message =
            reply(json!({"io": {"channel": "email", "reply_target": target().to_value()}}));
        assert_eq!(
            plan_reply(&message, "Yes, **ready**.", 0),
            ReplyPlan::Send {
                target: target(),
                markdown: "Yes, **ready**.".to_string(),
                attachments_left: 0,
            }
        );
        for context in [
            json!({"io": {"channel": "email"}}),
            json!({"io": {"reply_target": {"kind": "wapp_post", "address": "549", "params": {}}}}),
            json!({"writer": {"ilk": "ilk:x"}}),
        ] {
            assert!(matches!(
                plan_reply(&reply(context), "text", 0),
                ReplyPlan::Drop { .. }
            ));
        }
        let ReplyPlan::Drop { reason } = plan_reply(&message, "  ", 2) else {
            panic!("an attachment-only reply is not sent");
        };
        assert!(reason.contains("attachments"), "{reason}");
    }

    #[test]
    fn the_reply_is_from_the_ed_to_all_but_itself_and_its_answers_count() {
        let quoted = parse_mail(
            b"From: Juan <juan@lab.test>\r\nTo: laura@lab.test\r\nSubject: March delivery\r\n\
              Date: Sat, 28 Nov 2026 11:02:11 -0300\r\nMessage-ID: <abc@lab.test>\r\n\r\n\
              Is it ready?\r\n",
        )
        .unwrap();
        let quote = ReplyQuote::of(&quoted).unwrap();
        let built = compose(
            MAILBOX,
            Some("Laura"),
            &target(),
            "Yes, **ready**.",
            Some(&quote),
            1_795_874_600,
        )
        .unwrap();
        assert_eq!(built.recipients, vec!["juan@lab.test", "ana@lab.test"]);
        assert!(built.message_id.ends_with("@lab.test"));
        let sent = parse_mail(&built.raw).unwrap();
        assert_eq!(sent.subject, "Re: March delivery");
        assert_eq!(sent.in_reply_to, vec!["abc@lab.test"]);
        assert_eq!(sent.references, vec!["root@lab.test", "abc@lab.test"]);
        assert_eq!(
            sent.from.as_ref().map(|from| from.display()).as_deref(),
            Some("Laura <laura@lab.test>")
        );
        assert!(sent.text.starts_with("Yes, ready.\n\nOn Sat, 28 Nov 2026"));
        assert!(sent.text.ends_with("> Is it ready?"));

        let mut bound = LoopBound::new(LoopBoundConfig {
            answers: 1,
            minutes: 10,
        });
        let now = Instant::now();
        record_answers(&mut bound, MAILBOX, &target(), &built.recipients, now);
        let thread = thread_id(MAILBOX, "root@lab.test");
        assert!(bound.is_bound(&thread, "juan@lab.test", now));
        assert!(bound.is_bound(&thread, "ana@lab.test", now));
        assert!(!bound.is_bound(&thread, "laura@lab.test", now));
    }

    // FINDINGS A-380: a recipient the server refuses at the send is told to the conscious.

    /// The reply to `target` as it is sent, from Laura: a new Message-ID each time.
    fn sent(target: &MailReplyTarget) -> BuiltReply {
        compose(
            MAILBOX,
            Some("Laura"),
            target,
            "Yes, **ready**.",
            None,
            1_795_874_600,
        )
        .unwrap()
    }

    /// The notices of `refused` for `built`, each through the inbound processor as the node runs
    /// it, its message finished: what the conscious gets, one outcome per notice.
    async fn tell(
        processor: &mut InboundProcessor,
        region: &Region,
        built: &BuiltReply,
        refused: &[(&str, &str)],
    ) -> Vec<InboundOutcome> {
        let people = People {
            identity: region,
            tenant: Some(TENANT),
        };
        let refused: Vec<(String, String)> = refused
            .iter()
            .map(|(recipient, reply)| (recipient.to_string(), reply.to_string()))
            .collect();
        let (blob, root) = blob();
        let notices = refusal_notices(
            built,
            &refused,
            MAILBOX,
            IO_ILK,
            &people,
            &blob,
            &IoTextBlobConfig::default(),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(root);
        let mut outcomes = Vec::new();
        for notice in notices {
            assert_eq!(notice.notice, Some(NoticeKind::Bounce));
            let mut outcome = processor
                .process_inbound_with_context(
                    region,
                    None,
                    notice.identity_input,
                    None,
                    &notice.dedup_key,
                    notice.meta_context,
                    notice.payload,
                )
                .await;
            if let InboundOutcome::SendNow(message) = &mut outcome {
                finish_refusal(message, MAILBOX, &people);
            }
            outcomes.push(outcome);
        }
        outcomes
    }

    fn io_of(message: &Message) -> &serde_json::Value {
        &message.meta.context.as_ref().unwrap()["io"]
    }

    #[tokio::test]
    async fn a_refused_recipient_is_one_bounce_notice_in_the_replys_thread_with_no_reply_target() {
        let region = Region::new();
        let mut processor = processor();
        let built = sent(&target());
        assert_eq!(built.recipients, vec!["juan@lab.test", "ana@lab.test"]);

        let outcomes = tell(
            &mut processor,
            &region,
            &built,
            &[("ana@lab.test", "550 5.1.1 unknown user")],
        )
        .await;
        let [InboundOutcome::SendNow(message)] = &outcomes[..] else {
            panic!("one notice for the one refused recipient: {outcomes:?}");
        };
        assert!(matches!(
            message.routing.dst,
            Destination::Unicast(ref dst) if dst == CONSCIOUS
        ));
        // The IO writes it, to the ED.
        assert_eq!(message.meta.src_ilk.as_deref(), Some(IO_ILK));
        assert_eq!(
            message.meta.context.as_ref().unwrap()["writer"],
            json!({"ilk": IO_ILK})
        );
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(ED));
        assert_eq!(message.meta.ich.as_deref(), Some("email://laura@lab.test"));
        // The reply's thread, the one its answers count in (`record_answers`).
        let thread = thread_id(MAILBOX, &target().thread_root());
        assert_eq!(thread, thread_id(MAILBOX, "root@lab.test"));
        assert_eq!(message.meta.thread_id.as_deref(), Some(thread.as_str()));

        let io = io_of(message);
        assert_eq!(
            io["notice"],
            json!({
                "kind": "bounce",
                "detail": {"recipient": "ana@lab.test", "reply": "550 5.1.1 unknown user", "at": "send"}
            })
        );
        assert!(io.get("reply_target").is_none(), "{io}");
        // The context is the reply's: from the ED, its Message-ID, subject and people.
        assert_eq!(io["channel"], "email");
        assert_eq!(io["entrypoint"], json!({"mailbox": MAILBOX}));
        assert_eq!(
            io["sender"],
            json!({"address": MAILBOX, "name": "Laura", "ed": true})
        );
        assert_eq!(io["conversation"]["thread_id"], thread.as_str());
        assert_eq!(io["conversation"]["subject"], "Re: March delivery");
        assert_eq!(io["message"]["id"], format!("<{}>", built.message_id));
        assert_eq!(
            io["people"],
            json!({"to": [{"address": "juan@lab.test"}], "cc": [{"address": "ana@lab.test"}]})
        );
        assert_eq!(
            message.payload["content"],
            "[the reply was not delivered to ana@lab.test: the mail server refused that \
             recipient (550 5.1.1 unknown user)]"
        );

        // Told again, the same refusal of the same reply is dropped: it is told once.
        let again = tell(
            &mut processor,
            &region,
            &built,
            &[("ana@lab.test", "550 5.1.1 unknown user")],
        )
        .await;
        assert!(
            matches!(again[..], [InboundOutcome::DroppedDuplicate]),
            "{again:?}"
        );
    }

    #[tokio::test]
    async fn nothing_refused_tells_nothing() {
        let region = Region::new();
        let mut processor = processor();
        assert!(tell(&mut processor, &region, &sent(&target()), &[])
            .await
            .is_empty());
    }

    #[tokio::test]
    async fn each_refused_recipient_is_its_own_notice_and_every_one_when_all_are_refused() {
        let region = Region::new();
        let mut processor = processor();
        let target = MailReplyTarget {
            to: vec!["juan@lab.test".to_string(), "pedro@far.example".to_string()],
            ..target()
        };
        let thread = thread_id(MAILBOX, "root@lab.test");
        let check = |outcomes: &[InboundOutcome], refused: &[(&str, &str)]| {
            assert_eq!(outcomes.len(), refused.len(), "{outcomes:?}");
            for (outcome, (recipient, reply)) in outcomes.iter().zip(refused) {
                let InboundOutcome::SendNow(message) = outcome else {
                    panic!("{recipient}: {outcome:?}");
                };
                let io = io_of(message);
                assert_eq!(io["notice"]["kind"], "bounce");
                assert_eq!(
                    io["notice"]["detail"],
                    json!({"recipient": recipient, "reply": reply, "at": "send"})
                );
                assert!(io.get("reply_target").is_none(), "{io}");
                assert_eq!(message.meta.thread_id.as_deref(), Some(thread.as_str()));
                let text = message.payload["content"].as_str().unwrap();
                assert!(text.contains(recipient) && text.contains(reply), "{text}");
            }
        };

        // Two of three refused: one notice each.
        let built = sent(&target);
        assert_eq!(
            built.recipients,
            vec!["juan@lab.test", "pedro@far.example", "ana@lab.test"]
        );
        let refused = [
            ("pedro@far.example", "554 5.7.1 Relay access denied"),
            ("ana@lab.test", "550 5.1.1 unknown user"),
        ];
        check(
            &tell(&mut processor, &region, &built, &refused).await,
            &refused,
        );

        // Another reply with every recipient refused, sent to nobody: each one told, the two
        // told for the first reply too.
        let refused = [
            ("juan@lab.test", "550 5.1.1 unknown user"),
            ("pedro@far.example", "554 5.7.1 Relay access denied"),
            ("ana@lab.test", "550 5.1.1 unknown user"),
        ];
        check(
            &tell(&mut processor, &region, &sent(&target), &refused).await,
            &refused,
        );
    }
}
