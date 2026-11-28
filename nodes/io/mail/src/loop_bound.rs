//! The loop bound (docs/digital-executive-v1-stage-4.md §3.2, decided in §12.5): after `answers`
//! answers to one address in one thread within `minutes`, that address's next mails in the thread
//! reach the ED as a `loop_bound` notice, until the oldest of those answers leaves the window. It
//! stops a robot that answers everything with no mark. It counts in memory only: a restart forgets
//! it, and the bound starts again.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::parse::normalize_address;

/// The default answers before the bound (§12.5).
pub const DEFAULT_LOOP_BOUND_ANSWERS: u32 = 5;
/// The default window, in minutes (§12.5).
pub const DEFAULT_LOOP_BOUND_MINUTES: u32 = 10;
/// At most this many (thread, address) pairs are kept; the oldest goes first.
const MAX_PAIRS: usize = 10_000;

/// The bound's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopBoundConfig {
    pub answers: u32,
    pub minutes: u32,
}

impl Default for LoopBoundConfig {
    fn default() -> Self {
        Self {
            answers: DEFAULT_LOOP_BOUND_ANSWERS,
            minutes: DEFAULT_LOOP_BOUND_MINUTES,
        }
    }
}

impl LoopBoundConfig {
    fn window(&self) -> Duration {
        Duration::from_secs(u64::from(self.minutes) * 60)
    }
}

/// The answers sent lately, per thread and address.
#[derive(Debug, Default)]
pub struct LoopBound {
    config: LoopBoundConfig,
    answers: HashMap<(String, String), VecDeque<Instant>>,
}

impl LoopBound {
    pub fn new(config: LoopBoundConfig) -> Self {
        Self {
            config,
            answers: HashMap::new(),
        }
    }

    pub fn config(&self) -> LoopBoundConfig {
        self.config
    }

    /// New numbers (a config change); the answers counted so far stay.
    pub fn set_config(&mut self, config: LoopBoundConfig) {
        self.config = config;
    }

    /// An answer sent to `address` in `thread_id` at `now`.
    pub fn record_answer(&mut self, thread_id: &str, address: &str, now: Instant) {
        self.prune(now);
        if self.answers.len() >= MAX_PAIRS {
            self.drop_oldest();
        }
        self.answers
            .entry(key(thread_id, address))
            .or_default()
            .push_back(now);
    }

    /// Whether `address`'s mail in `thread_id` at `now` is past the bound: `answers` answers to it
    /// in the thread within the last `minutes`.
    pub fn is_bound(&mut self, thread_id: &str, address: &str, now: Instant) -> bool {
        self.prune(now);
        self.answers
            .get(&key(thread_id, address))
            .is_some_and(|sent| sent.len() >= self.config.answers.max(1) as usize)
    }

    fn prune(&mut self, now: Instant) {
        let window = self.config.window();
        self.answers.retain(|_, sent| {
            while sent
                .front()
                .is_some_and(|at| now.saturating_duration_since(*at) >= window)
            {
                sent.pop_front();
            }
            !sent.is_empty()
        });
    }

    fn drop_oldest(&mut self) {
        let oldest = self
            .answers
            .iter()
            .min_by_key(|(_, sent)| sent.back().copied())
            .map(|(pair, _)| pair.clone());
        if let Some(pair) = oldest {
            self.answers.remove(&pair);
        }
    }
}

fn key(thread_id: &str, address: &str) -> (String, String) {
    (thread_id.to_string(), normalize_address(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_answers_within_ten_minutes_bound_the_address_in_the_thread() {
        let mut bound = LoopBound::new(LoopBoundConfig::default());
        let start = Instant::now();
        for minute in 0..4 {
            bound.record_answer(
                "thread:1",
                "robot@lab.test",
                start + Duration::from_secs(minute * 60),
            );
        }
        let at = start + Duration::from_secs(5 * 60);
        assert!(!bound.is_bound("thread:1", "robot@lab.test", at), "four");
        bound.record_answer("thread:1", "Robot@Lab.test", at);
        assert!(bound.is_bound("thread:1", "robot@lab.test", at), "five");
        assert!(
            !bound.is_bound("thread:2", "robot@lab.test", at),
            "another thread"
        );
        assert!(
            !bound.is_bound("thread:1", "juan@lab.test", at),
            "another address"
        );
        // Ten minutes after the first answer, it leaves the window: four are left.
        assert!(!bound.is_bound(
            "thread:1",
            "robot@lab.test",
            start + Duration::from_secs(600)
        ));
    }

    #[test]
    fn the_numbers_come_from_the_config() {
        let mut bound = LoopBound::new(LoopBoundConfig {
            answers: 2,
            minutes: 1,
        });
        let start = Instant::now();
        bound.record_answer("t", "a@lab.test", start);
        bound.record_answer("t", "a@lab.test", start + Duration::from_secs(10));
        assert!(bound.is_bound("t", "a@lab.test", start + Duration::from_secs(20)));
        assert!(!bound.is_bound("t", "a@lab.test", start + Duration::from_secs(61)));
        assert_eq!(bound.config().answers, 2);
    }
}
