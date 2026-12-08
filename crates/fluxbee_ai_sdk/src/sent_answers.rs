//! The answers an agent sent lately, kept for word that one did not reach its node (FINDINGS A-454).
//!
//! The router keeps no message: an answer to an IO or a WF that is down, restarting or behind a link
//! that is down comes back to the agent as word of it (`fluxbee_sdk::delivery`), and so does one an IO
//! took but its channel's server did not for the moment (FINDINGS A-459). The agent, whose answer it is,
//! sends it again after 5, 10, 20 and 40 s, then each minute, for an hour. It is kept in memory: one that
//! waits to go again is lost if the agent ends before.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use fluxbee_sdk::delivery::{retry_delay, Undelivered, CODE_AI_RUNTIME_BUSY, RETRY_WINDOW};
use fluxbee_sdk::message_trace::TraceNote;
use serde_json::Value;
use tokio::time::Instant;

use crate::message::Message;

/// How long an answer is kept from its last try: as long as it may go again. The router says at once
/// that it did not reach its node. An IO sends one at a time, and gives back late what its server does
/// not take: each takes it a minute or more, and the rest wait behind.
const KEPT_FOR: Duration = RETRY_WINDOW;
/// How many answers are kept at most: the oldest leaves.
const KEPT_MAX: usize = 512;
/// What the trace says of an answer sent again.
const RESENT_ACT: &str = "resent";

/// An answer the agent sends, as it goes: its trace's entry is written at each try.
#[derive(Debug, Clone)]
pub(crate) struct SentAnswer {
    pub reply: Message,
    /// What its trace says of it: to whom, by the name the router stamps, and what the agent did.
    pub note: TraceNote,
    /// Which try it is, from 1.
    pub tries: u32,
    first: Instant,
    last: Instant,
}

impl SentAnswer {
    pub fn new(reply: Message, note: TraceNote) -> Self {
        let now = Instant::now();
        Self {
            reply,
            note,
            tries: 1,
            first: now,
            last: now,
        }
    }

    /// The same answer, for its next try. A refusal (`ai_runtime_busy`) keeps its trace as it was:
    /// cognition knows it by its one act.
    pub fn again(mut self) -> Self {
        let refusal =
            self.reply.payload.get("code").and_then(Value::as_str) == Some(CODE_AI_RUNTIME_BUSY);
        if self.tries == 1 && !refusal {
            self.note.act.push(RESENT_ACT.to_string());
        }
        self.tries += 1;
        self.last = Instant::now();
        self
    }

    /// How long until it goes again, on `word` that it did not reach its node: `None` when an hour
    /// of tries went by.
    pub fn goes_again(&self) -> Option<Duration> {
        let wait = retry_delay(self.tries);
        (self.first.elapsed() + wait < RETRY_WINDOW).then_some(wait)
    }

    /// How long ago it went first.
    pub fn age(&self) -> Duration {
        self.first.elapsed()
    }

    /// Whether `word` is of it: on its trace, from the router or from the node it went to.
    fn is_of(&self, word: &Undelivered) -> bool {
        self.reply.routing.trace_id == word.trace_id
            && (word.from.is_none() || word.from == self.note.to)
    }
}

/// The answers sent lately, the oldest first.
#[derive(Debug, Default)]
pub(crate) struct SentAnswers(Mutex<VecDeque<SentAnswer>>);

impl SentAnswers {
    fn kept(&self) -> MutexGuard<'_, VecDeque<SentAnswer>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|answer| answer.last.elapsed() < KEPT_FOR);
        kept
    }

    /// Keeps `answer` before it goes, since word of it can come before its send returns. On a trace
    /// with another one kept, it takes its place: word names the trace alone.
    pub fn keep(&self, answer: SentAnswer) {
        let trace_id = answer.reply.routing.trace_id.clone();
        let mut kept = self.kept();
        kept.retain(|other| other.reply.routing.trace_id != trace_id);
        kept.push_back(answer);
        while kept.len() > KEPT_MAX {
            kept.pop_front();
        }
    }

    /// Forgets the answer on `trace_id`, which did not go.
    pub fn forget(&self, trace_id: &str) {
        self.kept()
            .retain(|answer| answer.reply.routing.trace_id != trace_id);
    }

    /// Takes out the answer `word` is of. `None` when it is of none sent lately to whoever says it.
    pub fn undelivered(&self, word: &Undelivered) -> Option<SentAnswer> {
        let mut kept = self.kept();
        let at = kept.iter().position(|answer| answer.is_of(word))?;
        kept.remove(at)
    }
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use serde_json::json;

    use super::*;

    const IO: &str = "IO.email.imap.laura@worker1";

    fn answer(trace_id: &str) -> SentAnswer {
        let reply = Message {
            routing: Routing {
                src: "uuid-agent".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast("uuid-io".to_string()),
                ttl: 16,
                trace_id: trace_id.to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "hola"}),
        };
        let note = TraceNote {
            to: Some(IO.to_string()),
            act: vec!["answered".to_string()],
        };
        SentAnswer::new(reply, note)
    }

    fn word(trace_id: &str, from: Option<&str>) -> Undelivered {
        Undelivered {
            trace_id: trace_id.to_string(),
            reason: "NODE_NOT_FOUND".to_string(),
            passing: true,
            from: from.map(str::to_string),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn word_is_of_an_answer_from_the_router_or_the_node_it_went_to() {
        let sent = SentAnswers::default();
        sent.keep(answer("t-1"));
        assert!(sent.undelivered(&word("t-2", None)).is_none());
        let others = word("t-1", Some("AI.other@worker1"));
        assert!(sent.undelivered(&others).is_none());
        assert!(sent.undelivered(&word("t-1", Some(IO))).is_some());
        assert!(sent.undelivered(&word("t-1", None)).is_none(), "taken out");

        sent.keep(answer("t-3"));
        tokio::time::advance(KEPT_FOR).await;
        assert!(sent.undelivered(&word("t-3", None)).is_none(), "too old");

        for number in 0..=KEPT_MAX {
            sent.keep(answer(&format!("n-{number}")));
        }
        assert!(sent.undelivered(&word("n-0", None)).is_none());
        assert!(sent.undelivered(&word("n-1", None)).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_goes_again_for_an_hour() {
        let mut sent = answer("t-1");
        let mut waits = Vec::new();
        while let Some(wait) = sent.goes_again() {
            waits.push(wait.as_secs());
            tokio::time::advance(wait).await;
            sent = sent.again();
        }
        assert_eq!(waits[..6], [5, 10, 20, 40, 60, 60]);
        let last = waits.iter().sum::<u64>();
        assert!(last < 3_600 && last + 60 >= 3_600, "{last}");
        assert_eq!(sent.note.act, ["answered", "resent"], "said once");

        let mut refusal = answer("t-2");
        refusal.reply.payload = json!({"type": "error", "code": CODE_AI_RUNTIME_BUSY});
        refusal.note.act = vec!["busy".to_string()];
        assert_eq!(refusal.again().note.act, ["busy"]);
    }
}
