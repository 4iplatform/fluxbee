//! How the channel's sends and arrivals go, as the status reports them (docs/io/io-skeleton-v1.md
//! §4, row 4): what went and what did not since the node started, and the mark the node carries
//! while none goes. Three in a row that do not go mark it `DEGRADED`; three in a row that go, or a
//! new instance of the channel, clear it (the operator, 2026-12-05). The sends (FINDINGS A-440)
//! count what the channel was given to send; the arrivals (A-442) what `arrived` answered, `Ok` or
//! a lasting refusal. The node keeps working while marked: the mark is for whoever reads its
//! status, never a stop. An arrival not taken for the moment is neither: while it waits in its
//! channel, the status says why and since when (A-454).

use std::time::{Duration, Instant};

use fluxbee_sdk::managed_control_plane::ControlPlaneErrorInfo;
use serde_json::{json, Map, Value};

/// How many in a row that do not go mark the node, and how many in a row that go clear it.
pub(crate) const IN_A_ROW: u32 = 3;
/// The longest reason the status keeps, in characters: the channel's own words, which Fluxbee Cloud
/// reads in `last_error`.
pub(crate) const REASON_MAX_CHARS: usize = 300;

/// The words a tally is reported with: its status's keys, and its `last_error`'s code and message.
#[derive(Debug)]
pub(crate) struct Words {
    /// What it counts, as the message says it: `sends`.
    what: &'static str,
    /// One that goes, as the keys say it: `sent`.
    good: &'static str,
    /// One that does not: `failed`.
    bad: &'static str,
    /// Ones that go, as the message says it: `went out`.
    good_verb: &'static str,
    /// Ones that do not: `failed`.
    bad_verb: &'static str,
    /// The last that did not, as the message names it: `failure`.
    bad_noun: &'static str,
    /// The state while marked: `failing`.
    marked: &'static str,
    /// The `last_error`'s code while marked.
    code: &'static str,
    /// What names one that did not, besides its reason: `trace_id`.
    tag: &'static str,
}

/// The channel's sends: the answers for its writers and the skeleton's notices (A-440).
pub(crate) static SENDS: Words = Words {
    what: "sends",
    good: "sent",
    bad: "failed",
    good_verb: "went out",
    bad_verb: "failed",
    bad_noun: "failure",
    marked: "failing",
    code: "sends_failing",
    tag: "trace_id",
};

/// The channel's arrivals: taken, or refused for good (A-442).
pub(crate) static ARRIVALS: Words = Words {
    what: "arrivals",
    good: "taken",
    bad: "refused",
    good_verb: "were taken",
    bad_verb: "were refused",
    bad_noun: "refusal",
    marked: "refusing",
    code: "arrivals_refused",
    tag: "id",
};

/// The last one that did not go: why, in the channel's words, what names it, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Bad {
    reason: String,
    tag: Option<String>,
    at: Instant,
}

/// What waits in its channel: not taken for the moment, it is brought again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    reason: String,
    since: Instant,
    tries: u32,
}

/// A tally of what goes and what does not, in a row.
#[derive(Debug)]
pub(crate) struct Tally {
    words: &'static Words,
    good: u64,
    bad: u64,
    last_good: Option<Instant>,
    last_bad: Option<Bad>,
    good_in_a_row: u32,
    bad_in_a_row: u32,
    marked: bool,
    waiting: Option<Waiting>,
}

impl Tally {
    pub fn new(words: &'static Words) -> Self {
        Self {
            words,
            good: 0,
            bad: 0,
            last_good: None,
            last_bad: None,
            good_in_a_row: 0,
            bad_in_a_row: 0,
            marked: false,
            waiting: None,
        }
    }

    /// One went: a send went out, an arrival was taken. True when it clears the mark.
    pub fn ok(&mut self, now: Instant) -> bool {
        self.good += 1;
        self.last_good = Some(now);
        self.bad_in_a_row = 0;
        self.good_in_a_row = self.good_in_a_row.saturating_add(1);
        if self.marked && self.good_in_a_row >= IN_A_ROW {
            self.marked = false;
            return true;
        }
        false
    }

    /// One did not: a send failed (the channel answered `Failed`, its tries ran out, or it took too
    /// long), an arrival was refused for good. True when it marks the node.
    pub fn not_ok(&mut self, now: Instant, reason: &str, tag: Option<&str>) -> bool {
        self.bad += 1;
        self.last_bad = Some(Bad {
            reason: kept_reason(reason),
            tag: tag.map(str::to_string),
            at: now,
        });
        self.good_in_a_row = 0;
        self.bad_in_a_row = self.bad_in_a_row.saturating_add(1);
        if !self.marked && self.bad_in_a_row >= IN_A_ROW {
            self.marked = true;
            return true;
        }
        false
    }

    /// One is not taken for the moment, and is brought again: how many times in a row by now.
    pub fn waits(&mut self, now: Instant, reason: &str) -> u32 {
        let waiting = self.waiting.get_or_insert_with(|| Waiting {
            reason: String::new(),
            since: now,
            tries: 0,
        });
        waiting.reason = kept_reason(reason);
        waiting.tries = waiting.tries.saturating_add(1);
        waiting.tries
    }

    /// What waited does no more, if anything did: for how long.
    pub fn waited(&mut self, now: Instant) -> Option<Duration> {
        self.waiting
            .take()
            .map(|waiting| now.saturating_duration_since(waiting.since))
    }

    /// A new instance of the channel, which is how a fix comes (a new credential or config): the mark
    /// and the runs clear; the counts and the last that did not go stay.
    pub fn new_instance(&mut self) {
        self.marked = false;
        self.good_in_a_row = 0;
        self.bad_in_a_row = 0;
        self.waiting = None;
    }

    /// The status's `last_error` while the node is marked. It says it all, since Fluxbee Cloud reads
    /// `health_state` and `last_error`.
    pub fn problem(&self, now: Instant) -> Option<ControlPlaneErrorInfo> {
        let last = self.last_bad.as_ref().filter(|_| self.marked)?;
        let words = self.words;
        let ago = ago(now.saturating_duration_since(last.at));
        let message = if self.bad_in_a_row > 0 {
            format!(
                "{} {} in a row {}; the last {ago} ago: {}",
                self.bad_in_a_row, words.what, words.bad_verb, last.reason
            )
        } else {
            format!(
                "{IN_A_ROW} {} in a row {}, and {} of the {IN_A_ROW} in a row that clear it {} \
                 since; the last {} {ago} ago: {}",
                words.what,
                words.bad_verb,
                self.good_in_a_row,
                words.good_verb,
                words.bad_noun,
                last.reason
            )
        };
        Some(ControlPlaneErrorInfo {
            code: words.code.to_string(),
            message,
        })
    }

    /// Its status extension: the state, the counts since the node started, the runs, and the last
    /// that went and the last that did not, by how long ago (as `extensions.ai_runtime` says it).
    pub fn status(&self, now: Instant) -> Value {
        let words = self.words;
        let ms_ago = |at: Instant| now.saturating_duration_since(at).as_millis() as u64;
        let mut status = Map::new();
        let state = if self.marked { words.marked } else { "ok" };
        status.insert("state".to_string(), json!(state));
        status.insert(words.good.to_string(), json!(self.good));
        status.insert(words.bad.to_string(), json!(self.bad));
        status.insert(
            format!("{}_in_a_row", words.good),
            json!(self.good_in_a_row),
        );
        status.insert(format!("{}_in_a_row", words.bad), json!(self.bad_in_a_row));
        status.insert(
            format!("last_{}_ms_ago", words.good),
            json!(self.last_good.map(ms_ago)),
        );
        status.insert(
            format!("last_{}_ms_ago", words.bad),
            json!(self.last_bad.as_ref().map(|bad| ms_ago(bad.at))),
        );
        status.insert(
            format!("last_{}", words.bad_noun),
            json!(self.last_bad.as_ref().map(|bad| {
                let mut last = Map::new();
                last.insert("reason".to_string(), json!(bad.reason));
                last.insert(words.tag.to_string(), json!(bad.tag));
                last
            })),
        );
        if let Some(waiting) = &self.waiting {
            let waiting = json!({"reason": waiting.reason, "since_ms_ago": ms_ago(waiting.since),
                                 "tries": waiting.tries});
            status.insert("waiting".to_string(), waiting);
        }
        Value::Object(status)
    }

    #[cfg(test)]
    pub fn is_marked(&self) -> bool {
        self.marked
    }
}

/// A reason as the status keeps it: on one line, at most `REASON_MAX_CHARS` characters.
fn kept_reason(reason: &str) -> String {
    let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return "the channel gave no reason".to_string();
    }
    if line.chars().count() <= REASON_MAX_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(REASON_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// How long ago, as a person reads it: seconds, then minutes, then hours.
fn ago(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match seconds {
        0..=119 => format!("{seconds} s"),
        120..=7_199 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3_600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn three_failures_in_a_row_mark_the_node_and_three_sends_clear_it() {
        let start = Instant::now();
        let mut sends = Tally::new(&SENDS);
        assert!(!sends.not_ok(start, "smtp 535 authentication failed", Some("t-1")));
        assert!(!sends.not_ok(start + S, "smtp 535 authentication failed", Some("t-2")));
        assert!(sends.problem(start + S).is_none());
        assert!(sends.not_ok(start + 2 * S, "smtp 535 authentication failed", Some("t-3")));
        assert!(sends.is_marked());
        let problem = sends.problem(start + 16 * S).unwrap();
        assert_eq!(problem.code, "sends_failing");
        assert_eq!(
            problem.message,
            "3 sends in a row failed; the last 14 s ago: smtp 535 authentication failed"
        );

        assert!(!sends.ok(start + 20 * S));
        assert!(!sends.ok(start + 21 * S));
        let recovering = sends.problem(start + 22 * S).unwrap();
        assert!(
            recovering
                .message
                .contains("2 of the 3 in a row that clear it went out since; the last failure"),
            "{}",
            recovering.message
        );
        assert!(sends.ok(start + 22 * S));
        assert!(sends.problem(start + 23 * S).is_none());

        let status = sends.status(start + 23 * S);
        assert_eq!(status["state"], "ok");
        assert_eq!(status["sent"], 3);
        assert_eq!(status["failed"], 3);
        assert_eq!(status["sent_in_a_row"], 3);
        assert_eq!(status["failed_in_a_row"], 0);
        assert_eq!(status["last_sent_ms_ago"], 1_000);
        assert_eq!(status["last_failed_ms_ago"], 21_000);
        assert_eq!(status["last_failure"]["trace_id"], "t-3");
    }

    #[test]
    fn arrivals_refused_in_a_row_mark_the_node_in_their_own_words() {
        let start = Instant::now();
        let mut arrivals = Tally::new(&ARRIVALS);
        assert!(!arrivals.ok(start));
        for (n, id) in ["<a1@x>", "<a2@x>", "<a3@x>"].iter().enumerate() {
            let marks = arrivals.not_ok(start + S, "identity_refused: ILK_DELETED", Some(id));
            assert_eq!(marks, n == 2, "the third marks");
        }
        let problem = arrivals.problem(start + 3 * S).unwrap();
        assert_eq!(problem.code, "arrivals_refused");
        assert_eq!(
            problem.message,
            "3 arrivals in a row were refused; the last 2 s ago: identity_refused: ILK_DELETED"
        );
        let status = arrivals.status(start + 3 * S);
        assert_eq!(status["state"], "refusing");
        assert_eq!(status["taken"], 1);
        assert_eq!(status["refused"], 3);
        assert_eq!(status["taken_in_a_row"], 0);
        assert_eq!(status["refused_in_a_row"], 3);
        assert_eq!(status["last_taken_ms_ago"], 3_000);
        assert_eq!(status["last_refused_ms_ago"], 2_000);
        assert_eq!(
            status["last_refusal"]["reason"],
            "identity_refused: ILK_DELETED"
        );
        assert_eq!(status["last_refusal"]["id"], "<a3@x>");

        arrivals.ok(start + 4 * S);
        let recovering = arrivals.problem(start + 4 * S).unwrap();
        assert!(
            recovering
                .message
                .contains("1 of the 3 in a row that clear it were taken since; the last refusal"),
            "{}",
            recovering.message
        );
        arrivals.ok(start + 4 * S);
        assert!(arrivals.ok(start + 4 * S), "the third taken clears it");
        assert_eq!(arrivals.status(start + 4 * S)["state"], "ok");
    }

    #[test]
    fn one_that_goes_between_failures_starts_the_run_again() {
        // Two that fail, one that goes, two that fail, one that goes: never three in a row.
        let now = Instant::now();
        let mut sends = Tally::new(&SENDS);
        for _ in 0..2 {
            assert!(!sends.not_ok(now, "timeout", None));
            assert!(!sends.not_ok(now, "timeout", None));
            assert!(!sends.ok(now));
        }
        assert!(!sends.is_marked());
        assert_eq!(sends.status(now)["failed"], 4);
        assert_eq!(sends.status(now)["state"], "ok");
    }

    #[test]
    fn a_failure_while_recovering_keeps_the_mark() {
        let now = Instant::now();
        let mut sends = Tally::new(&SENDS);
        for _ in 0..3 {
            sends.not_ok(now, "unreachable", None);
        }
        sends.ok(now);
        sends.ok(now);
        assert!(!sends.not_ok(now, "unreachable", None));
        assert!(sends.is_marked());
        assert!(!sends.ok(now));
        assert!(!sends.ok(now));
        assert!(sends.ok(now));
        assert!(!sends.is_marked());
    }

    #[test]
    fn a_new_instance_clears_the_mark_and_keeps_the_counts() {
        let now = Instant::now();
        let mut sends = Tally::new(&SENDS);
        for _ in 0..4 {
            sends.not_ok(now, "auth failed", Some("t-9"));
        }
        assert!(sends.is_marked());
        sends.new_instance();
        assert!(!sends.is_marked());
        assert!(sends.problem(now).is_none());
        let status = sends.status(now);
        assert_eq!(status["failed"], 4);
        assert_eq!(status["failed_in_a_row"], 0);
        assert_eq!(status["last_failure"]["reason"], "auth failed");
    }

    #[test]
    fn what_waits_in_its_channel_is_told_until_it_is_taken() {
        let start = Instant::now();
        let mut arrivals = Tally::new(&ARRIVALS);
        assert_eq!(arrivals.waits(start, "router_down"), 1);
        assert_eq!(
            arrivals.waits(start + 5 * S, "undelivered: NODE_NOT_FOUND"),
            2
        );
        let status = arrivals.status(start + 7 * S);
        assert_eq!(
            status["waiting"],
            json!({"reason": "undelivered: NODE_NOT_FOUND", "since_ms_ago": 7_000, "tries": 2})
        );
        assert_eq!(status["state"], "ok", "a wait marks nothing");
        assert_eq!(arrivals.waited(start + 15 * S), Some(15 * S));
        assert_eq!(arrivals.waited(start + 15 * S), None);
        assert!(arrivals.status(start + 15 * S).get("waiting").is_none());
    }

    #[test]
    fn a_reason_is_kept_on_one_line_and_cut() {
        assert_eq!(
            kept_reason("550 5.1.1\r\n  mailbox\tunavailable "),
            "550 5.1.1 mailbox unavailable"
        );
        assert_eq!(kept_reason("  "), "the channel gave no reason");
        let long = kept_reason(&"é".repeat(REASON_MAX_CHARS + 50));
        assert_eq!(long.chars().count(), REASON_MAX_CHARS);
        assert!(long.ends_with('…'));
        assert_eq!(ago(Duration::from_secs(119)), "119 s");
        assert_eq!(ago(Duration::from_secs(600)), "10 min");
        assert_eq!(ago(Duration::from_secs(3 * 3_600 + 5)), "3 h");
    }

    #[test]
    fn a_node_that_never_sent_nor_took_reads_ok_with_nothing_last() {
        for words in [&SENDS, &ARRIVALS] {
            let status = Tally::new(words).status(Instant::now());
            assert_eq!(status["state"], "ok");
            assert_eq!(status[words.good], 0);
            assert!(status[format!("last_{}_ms_ago", words.good)].is_null());
            assert!(status[format!("last_{}", words.bad_noun)].is_null());
        }
    }
}
