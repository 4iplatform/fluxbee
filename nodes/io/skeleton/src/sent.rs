//! The messages sent to Fluxbee lately, by their trace, and what word of one makes the skeleton do
//! (docs/io/io-skeleton-v1.md §4, row 9): the router says it did not reach its node, or its node did
//! not take it, or answered it with an error.
//!
//! A message is not lost while its node is down (FINDINGS A-454). In its first moment it goes back
//! to its channel, which brings it again: a whole message, as a mail, that its channel kept; a
//! window's, whose pieces its channel reads again. Past that moment it is sent again from here, and
//! its writer is told when it could not go.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use fluxbee_sdk::delivery::{retry_delay, Undelivered, REASON_FRAME_TOO_LARGE};
use fluxbee_sdk::protocol::{Destination, Message};
use tokio::sync::oneshot;

use crate::message::{NotTaken, Notice, Outbound, Reply};
use crate::outbound::{notice_text, AnsweredError, FRONTDESK, UNAVAILABLE};

/// How long a message is sent again, from its first try.
const RESENT_FOR: Duration = Duration::from_secs(15 * 60);
/// How long it is remembered: a minute more, for word of its last try.
const SENT_FOR: Duration = Duration::from_secs(16 * 60);
/// How many sent messages are remembered at most.
const SENT_MAX: usize = 10_000;
/// How many times a message joined from pieces goes again to a node that does not take it for the
/// moment: its writer waits in front of a chat, and is told soon (the operator, 2026-12-01).
const CHAT_RESENDS_MAX: u32 = 2;

/// A message sent to Fluxbee, remembered for word of it.
#[derive(Debug)]
pub(crate) struct SentEntry {
    message: Message,
    /// How its writer is told; none for an arrival nothing answers, as a machine's mail.
    reply: Option<Reply>,
    /// How many times it went.
    tries: u32,
    /// It arrived whole, as a mail: nobody waits in front of a chat for its answer.
    whole: bool,
    /// Who hears that it did not reach its node, in its first moment: its channel then has it
    /// again.
    first_word: Option<oneshot::Sender<NotTaken>>,
}

impl SentEntry {
    /// A message about to go: `whole` when it arrived so, as a mail; joined from a chat's pieces
    /// otherwise. `first_word` hears that it did not reach its node, while that is waited for.
    pub fn new(
        message: Message,
        reply: Option<Reply>,
        whole: bool,
        first_word: Option<oneshot::Sender<NotTaken>>,
    ) -> Self {
        Self {
            message,
            reply,
            tries: 1,
            whole,
            first_word,
        }
    }

    /// Whether word of it may come from `from`: the node it went to, any node when the router
    /// resolved it, or the router itself (`None`). And the frontdesk, by its fixed name: the router
    /// takes there what a person being registered writes, whatever node the message named, and
    /// the frontdesk gives back one that is not for it (docs/registration-by-capability-v1.md §6,
    /// detail 2), which then goes again as one its node did not take.
    fn may_hear(&self, from: Option<&str>) -> bool {
        match (&self.message.routing.dst, from) {
            (Destination::Unicast(node), Some(from)) => node == from || from == FRONTDESK,
            _ => true,
        }
    }

    /// Gives it back to its channel with `refusal`, if that still waits for its first word.
    fn give_back(&mut self, refusal: NotTaken) -> bool {
        self.first_word
            .take()
            .is_some_and(|waits| waits.send(refusal).is_ok())
    }

    /// Its writer told, with `reason`'s fixed text.
    fn told(self, reason: &str) -> SentAction {
        let Some(reply) = self.reply else {
            return SentAction::Untold;
        };
        // The notice answers the message that did not go: its writer alone.
        let answers = self
            .message
            .meta
            .context
            .as_ref()
            .and_then(|context| context.pointer("/io/message/id"))
            .and_then(|id| id.as_str())
            .map(str::to_string);
        SentAction::Tell(Outbound {
            text: notice_text(reason).to_string(),
            files: Vec::new(),
            reply,
            answers,
            thread_id: self.message.meta.thread_id,
            notice: Some(Notice {
                reason: reason.to_string(),
            }),
            person_name: None,
            forward: None,
            cc: Vec::new(),
        })
    }
}

/// What word of a sent message makes the skeleton do.
#[derive(Debug)]
pub(crate) enum SentAction {
    /// Nothing more: its channel has it again.
    GivenBack,
    /// It goes again after this wait.
    Resend(Box<Message>, Duration),
    /// Its writer is told, as the channel allows.
    Tell(Outbound),
    /// Nothing answers its arrival: nobody is told.
    Untold,
}

/// A whole message's refusal, from word that it did not reach its node. It is for the moment: the
/// node's trouble, never the arrival's, except a message too large for a frame, which never goes.
fn refusal(word: &Undelivered) -> NotTaken {
    let reason = format!("undelivered: {}", word.reason);
    if word.from.is_none() && word.reason == REASON_FRAME_TOO_LARGE {
        NotTaken::lasting(&reason)
    } else {
        NotTaken::new(&reason)
    }
}

/// The messages sent to Fluxbee lately, by their trace.
#[derive(Default)]
pub(crate) struct SentMemory {
    entries: HashMap<String, (SentEntry, Instant)>,
    order: VecDeque<(String, Instant)>,
}

impl SentMemory {
    /// Remembers a message before it goes: word of it can come before its send returns.
    pub fn remember(&mut self, entry: SentEntry, now: Instant) {
        self.expire(now);
        let trace_id = entry.message.routing.trace_id.clone();
        self.entries.insert(trace_id.clone(), (entry, now));
        self.order.push_back((trace_id, now));
        while self.order.len() > SENT_MAX {
            if let Some((old, _)) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
    }

    /// Forgets a message that did not go.
    pub fn forget(&mut self, trace_id: &str) {
        self.entries.remove(trace_id);
    }

    /// What to do on `word` that a message did not reach its node; `None` when it is of no message
    /// sent lately to whoever says it.
    ///
    /// - A message whose first word is still waited for goes back to its channel, unless its node
    ///   refused it for good.
    /// - Past that, what passes is sent again after 5, 10, 20 and 40 s, then each minute, for 15
    ///   minutes; a chat's to a busy node, twice.
    /// - What does not pass, or not in that time, is told to its writer.
    pub fn undelivered(&mut self, word: &Undelivered, now: Instant) -> Option<SentAction> {
        self.expire(now);
        let (entry, at) = self.entries.get_mut(&word.trace_id)?;
        if !entry.may_hear(word.from.as_deref()) {
            return None;
        }
        // The router speaks of the way to the node, never of what the message says.
        let by_the_router = word.from.is_none();
        if (by_the_router || word.passing) && entry.give_back(refusal(word)) {
            self.entries.remove(&word.trace_id);
            return Some(SentAction::GivenBack);
        }
        let wait = retry_delay(entry.tries);
        let in_time = now.duration_since(*at) + wait < RESENT_FOR;
        let chat_told = !by_the_router && !entry.whole && entry.tries > CHAT_RESENDS_MAX;
        if word.passing && in_time && !chat_told {
            entry.tries += 1;
            return Some(SentAction::Resend(Box::new(entry.message.clone()), wait));
        }
        let (entry, _) = self.entries.remove(&word.trace_id)?;
        Some(entry.told(if by_the_router || word.passing {
            UNAVAILABLE
        } else {
            &word.reason
        }))
    }

    /// What to do on `error`, which `msg` gives for an answer (FINDINGS A-452); `None` when it
    /// answers no message sent lately to its sender, or one already told. A whole message whose
    /// channel waits for its first word goes back to it when the error passes, as an agent's that
    /// waits for its config; otherwise its writer is told. An agent that did not run it says so with
    /// word of its own (`Undelivered::of`).
    pub fn failed(
        &mut self,
        msg: &Message,
        error: &AnsweredError,
        now: Instant,
    ) -> Option<SentAction> {
        self.expire(now);
        let trace_id = msg.routing.trace_id.as_str();
        let (entry, _) = self.entries.get_mut(trace_id)?;
        if !entry.may_hear(msg.routing.src_l2_name.as_deref()) {
            return None;
        }
        let refusal = NotTaken::new(&format!("undelivered: {}", error.code));
        let given_back = error.retryable && entry.give_back(refusal);
        let (entry, _) = self.entries.remove(trace_id)?;
        if given_back {
            return Some(SentAction::GivenBack);
        }
        Some(entry.told(error.reason()))
    }

    fn expire(&mut self, now: Instant) {
        while let Some((id, at)) = self.order.front() {
            if now.duration_since(*at) < SENT_FOR {
                break;
            }
            self.entries.remove(id);
            self.order.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::protocol::{build_unreachable, Meta, Routing};
    use fluxbee_sdk::rpc::build_not_taken;
    use serde_json::{json, Value};

    const AGENT: &str = "AI.sales@motherbee";

    fn message(dst: Option<&str>) -> Message {
        Message {
            routing: Routing {
                src: "uuid-io".to_string(),
                src_l2_name: None,
                dst: dst.map_or(Destination::Resolve, |node| {
                    Destination::Unicast(node.to_string())
                }),
                ttl: 16,
                trace_id: "trace-9".to_string(),
            },
            meta: Meta {
                thread_id: Some("thread:1".to_string()),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "hola"}),
        }
    }

    fn reply() -> Option<Reply> {
        Some(Reply {
            kind: "chat".to_string(),
            address: "c-1".to_string(),
            params: Value::Null,
        })
    }

    /// A memory with one message: from a chat's pieces, or whole, with its channel's side.
    fn chat(dst: Option<&str>, now: Instant) -> SentMemory {
        let mut memory = SentMemory::default();
        memory.remember(SentEntry::new(message(dst), reply(), false, None), now);
        memory
    }

    fn whole(now: Instant) -> (SentMemory, oneshot::Receiver<NotTaken>) {
        let (first_word, heard) = oneshot::channel();
        let mut memory = SentMemory::default();
        let entry = SentEntry::new(message(Some(AGENT)), reply(), true, Some(first_word));
        memory.remember(entry, now);
        (memory, heard)
    }

    fn routers(reason: &str) -> Undelivered {
        let word = build_unreachable("router", "uuid-io", "trace-9", AGENT, reason);
        Undelivered::of(&word).expect("the router's word")
    }

    fn nodes(from: &str, reason: &str, retryable: bool) -> Undelivered {
        let mut word = build_not_taken("uuid-ai", &message(Some(from)), reason, retryable, "");
        word.routing.src_l2_name = Some(from.to_string());
        Undelivered::of(&word).expect("the node's word")
    }

    fn error(from: &str) -> Message {
        let mut msg = message(None);
        msg.routing.src_l2_name = Some(from.to_string());
        msg
    }

    /// The waits of `word`, said of each try, until the writer is told: those, and the notice.
    fn waits(memory: &mut SentMemory, word: &Undelivered, start: Instant) -> (Vec<u64>, Outbound) {
        let mut now = start;
        let mut waits = Vec::new();
        loop {
            match memory.undelivered(word, now) {
                Some(SentAction::Resend(_, wait)) => {
                    waits.push(wait.as_secs());
                    now += wait;
                }
                Some(SentAction::Tell(notice)) => {
                    assert!(memory.undelivered(word, now).is_none(), "told once");
                    return (waits, notice);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_whole_message_goes_back_to_its_channel_while_that_waits() {
        let now = Instant::now();
        for (word, lasting) in [
            (routers("NODE_NOT_FOUND"), false),
            (routers("VPN_BLOCKED"), false),
            (routers(REASON_FRAME_TOO_LARGE), true),
            (nodes(AGENT, "node_busy", true), false),
        ] {
            let (mut memory, mut heard) = whole(now);
            let action = memory.undelivered(&word, now);
            assert!(matches!(action, Some(SentAction::GivenBack)), "{action:?}");
            let refusal = heard.try_recv().expect("its channel hears it");
            assert_eq!(refusal.reason, format!("undelivered: {}", word.reason));
            assert_eq!(refusal.lasting, lasting, "{}", word.reason);
            assert!(memory.undelivered(&word, now).is_none());
        }

        // Its node refused it for good: it was taken, and its writer is told.
        let (mut memory, mut heard) = whole(now);
        let action = memory.undelivered(&nodes(AGENT, "not_expected", false), now);
        let Some(SentAction::Tell(notice)) = action else {
            panic!("{action:?}");
        };
        assert!(notice.text.starts_with("I wasn't"));
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn a_message_taken_goes_again_for_15_minutes_and_then_its_writer_is_told() {
        let now = Instant::now();
        let (mut memory, heard) = whole(now);
        drop(heard);
        let (seconds, notice) = waits(&mut memory, &routers("NODE_NOT_FOUND"), now);
        assert_eq!(seconds[..6], [5, 10, 20, 40, 60, 60]);
        let last = seconds.iter().sum::<u64>();
        assert!(last < 15 * 60 && last + 60 >= 15 * 60, "{last}");
        assert!(notice
            .text
            .starts_with("I can't take your message right now"));
        assert_eq!(notice.reply.address, "c-1");
        assert_eq!(notice.thread_id.as_deref(), Some("thread:1"));

        // What the node gives back while it stops goes again too, however long that takes.
        let (mut memory, heard) = whole(now);
        drop(heard);
        let (seconds, _) = waits(&mut memory, &nodes(AGENT, "node_busy", true), now);
        assert!(seconds.len() > 6);

        // What does not pass is told at once.
        let (seconds, _) = waits(&mut chat(Some(AGENT), now), &routers("VPN_BLOCKED"), now);
        assert!(seconds.is_empty());
    }

    #[test]
    fn a_chat_to_a_busy_node_goes_twice_more_and_then_its_writer_is_told() {
        let now = Instant::now();
        let busy = nodes(AGENT, "node_busy", true);
        let (seconds, notice) = waits(&mut chat(Some(AGENT), now), &busy, now);
        assert_eq!(seconds, [5, 10]);
        assert_eq!(notice.notice.expect("a notice").reason, UNAVAILABLE);
    }

    /// A window's message hears its first word as a whole one does, and goes back to its channel,
    /// which reads its pieces again; past that moment a chat's rule stands: twice more to a busy
    /// node, then its writer is told.
    #[test]
    fn a_windows_message_goes_back_in_its_first_moment_and_is_a_chats_after() {
        let now = Instant::now();
        let window = |first_word| {
            let mut memory = SentMemory::default();
            let entry = SentEntry::new(message(Some(AGENT)), reply(), false, Some(first_word));
            memory.remember(entry, now);
            memory
        };
        let (first_word, mut heard) = oneshot::channel();
        let mut memory = window(first_word);
        let action = memory.undelivered(&routers("NODE_NOT_FOUND"), now);
        assert!(matches!(action, Some(SentAction::GivenBack)), "{action:?}");
        let refusal = heard.try_recv().expect("its channel hears it");
        assert_eq!(refusal.reason, "undelivered: NODE_NOT_FOUND");
        assert!(!refusal.lasting);

        // Its first moment over, nobody waits for that word.
        let (first_word, heard) = oneshot::channel();
        drop(heard);
        let busy = nodes(AGENT, "node_busy", true);
        let (seconds, notice) = waits(&mut window(first_word), &busy, now);
        assert_eq!(seconds, [5, 10]);
        assert_eq!(notice.notice.expect("a notice").reason, UNAVAILABLE);
    }

    #[test]
    fn word_is_heard_only_from_the_router_or_the_node_the_message_went_to() {
        let now = Instant::now();
        let mut memory = chat(Some(AGENT), now);
        let others = nodes("WF.other@motherbee", "not_expected", false);
        assert!(memory.undelivered(&others, now).is_none());
        let its = nodes(AGENT, "not_expected", false);
        assert!(matches!(
            memory.undelivered(&its, now),
            Some(SentAction::Tell(_))
        ));

        let mut resolved = chat(None, now);
        assert!(matches!(
            resolved.undelivered(&others, now),
            Some(SentAction::Tell(_))
        ));
        let mut old = chat(None, now);
        assert!(old.undelivered(&others, now + SENT_FOR).is_none());
    }

    #[test]
    fn an_error_for_an_answer_is_told_to_the_writer_once() {
        let now = Instant::now();
        let lasting = AnsweredError {
            code: "invalid_payload".to_string(),
            retryable: false,
        };
        let mut memory = chat(Some(AGENT), now);
        let others = memory.failed(&error("AI.other@motherbee"), &lasting, now);
        assert!(others.is_none());
        let action = memory.failed(&error(AGENT), &lasting, now);
        let Some(SentAction::Tell(notice)) = action else {
            panic!("{action:?}");
        };
        assert_eq!(notice.text, "I couldn't take your message.");
        assert!(memory.failed(&error(AGENT), &lasting, now).is_none());

        // A machine's mail: nothing answers it, so nobody is told.
        memory.remember(SentEntry::new(message(Some(AGENT)), None, true, None), now);
        assert!(matches!(
            memory.failed(&error(AGENT), &lasting, now),
            Some(SentAction::Untold)
        ));

        // An agent that waits for its config says so at once: the mail waits in its mailbox.
        let waiting = AnsweredError {
            code: "node_not_configured".to_string(),
            retryable: true,
        };
        let (mut memory, mut heard) = whole(now);
        assert!(matches!(
            memory.failed(&error(AGENT), &waiting, now),
            Some(SentAction::GivenBack)
        ));
        let refusal = heard.try_recv().expect("its channel hears it");
        assert_eq!(refusal.reason, "undelivered: node_not_configured");
    }

    /// The router took a registering person's message to the frontdesk, which gives it back: its
    /// word is heard as the word of the node the message named.
    #[test]
    fn the_frontdesks_word_is_heard_as_the_nodes() {
        let now = Instant::now();
        let given_back = nodes(FRONTDESK, "no_registration", true);

        // A mail goes back to its mailbox, which brings it again.
        let (mut memory, mut heard) = whole(now);
        assert!(matches!(
            memory.undelivered(&given_back, now),
            Some(SentAction::GivenBack)
        ));
        let refusal = heard.try_recv().expect("its channel hears it");
        assert_eq!(refusal.reason, "undelivered: no_registration");

        // A chat's message goes again from here.
        let mut memory = chat(Some(AGENT), now);
        assert!(matches!(
            memory.undelivered(&given_back, now),
            Some(SentAction::Resend(_, _))
        ));

        // An error it answers is told to the writer, as its node's.
        let lasting = AnsweredError {
            code: "invalid_payload".to_string(),
            retryable: false,
        };
        let mut memory = chat(Some(AGENT), now);
        assert!(matches!(
            memory.failed(&error(FRONTDESK), &lasting, now),
            Some(SentAction::Tell(_))
        ));
    }
}
