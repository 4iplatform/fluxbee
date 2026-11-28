//! The AI's reply as a mail (docs/digital-executive-v1-stage-4.md §3.5): the reply carries back
//! the `reply_target` the mail's message had (`meta.context.io.reply_target`, kind `mail_reply`),
//! so the node keeps no state; its text is the ED's markdown. The reply is built with io-mail,
//! from the ED's name and address, the previous mail quoted below; once sent, each recipient
//! counts an answer in the loop bound.

use std::time::Instant;

use fluxbee_sdk::protocol::Message;
use io_mail::context::MailReplyTarget;
use io_mail::loop_bound::LoopBound;
use io_mail::reply::{build_reply, new_message_id, BuiltReply, ReplyDraft, ReplyError, ReplyQuote};
use io_mail::thread::thread_id;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbound::tests::MAILBOX;
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use io_mail::loop_bound::LoopBoundConfig;
    use io_mail::parse_mail;
    use serde_json::json;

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
}
