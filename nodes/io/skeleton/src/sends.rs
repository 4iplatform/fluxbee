//! How the channel's sends go, as the status reports them (docs/io/io-skeleton-v1.md §4, row 4;
//! FINDINGS A-440): what went out and what failed since the node started, and the mark the node
//! carries while its channel does not send. Three sends in a row that fail mark it `DEGRADED`; three
//! in a row that go out, or a new instance of the channel, clear it (the operator, 2026-12-05). The
//! node keeps sending while marked: the mark is for whoever reads its status, never a stop.

use std::time::{Duration, Instant};

use fluxbee_sdk::managed_control_plane::ControlPlaneErrorInfo;
use serde_json::{json, Value};

/// How many sends in a row that fail mark the node, and how many in a row that go out clear it.
pub(crate) const IN_A_ROW: u32 = 3;
/// The longest failure reason the status keeps, in characters: the channel's own words, which
/// Fluxbee Cloud reads in `last_error`.
pub(crate) const REASON_MAX_CHARS: usize = 300;
/// The code of the status's `last_error` while the node is marked.
pub(crate) const SENDS_FAILING: &str = "sends_failing";

/// The last send that failed: why, in the channel's words, its message's trace, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    reason: String,
    trace_id: Option<String>,
    at: Instant,
}

/// The sends the channel was given: the answers for its writers and the skeleton's notices.
#[derive(Debug, Default)]
pub(crate) struct Sends {
    sent: u64,
    failed: u64,
    last_sent: Option<Instant>,
    last_failure: Option<Failure>,
    sent_in_a_row: u32,
    failed_in_a_row: u32,
    failing: bool,
}

impl Sends {
    /// A send went out. True when it clears the mark.
    pub fn went(&mut self, now: Instant) -> bool {
        self.sent += 1;
        self.last_sent = Some(now);
        self.failed_in_a_row = 0;
        self.sent_in_a_row = self.sent_in_a_row.saturating_add(1);
        if self.failing && self.sent_in_a_row >= IN_A_ROW {
            self.failing = false;
            return true;
        }
        false
    }

    /// A send failed: the channel answered `Failed`, its tries ran out, or it took too long. True when
    /// it marks the node.
    pub fn failed(&mut self, now: Instant, reason: &str, trace_id: Option<&str>) -> bool {
        self.failed += 1;
        self.last_failure = Some(Failure {
            reason: kept_reason(reason),
            trace_id: trace_id.map(str::to_string),
            at: now,
        });
        self.sent_in_a_row = 0;
        self.failed_in_a_row = self.failed_in_a_row.saturating_add(1);
        if !self.failing && self.failed_in_a_row >= IN_A_ROW {
            self.failing = true;
            return true;
        }
        false
    }

    /// A new instance of the channel, which is how a fix comes (a new credential or config): the mark
    /// and the runs clear; the counts and the last failure stay.
    pub fn new_instance(&mut self) {
        self.failing = false;
        self.sent_in_a_row = 0;
        self.failed_in_a_row = 0;
    }

    /// The status's `last_error` while the node is marked. It says it all, since Fluxbee Cloud reads
    /// `health_state` and `last_error` and not the extensions.
    pub fn problem(&self, now: Instant) -> Option<ControlPlaneErrorInfo> {
        let last = self.last_failure.as_ref().filter(|_| self.failing)?;
        let ago = ago(now.saturating_duration_since(last.at));
        let message = if self.failed_in_a_row > 0 {
            format!(
                "{} sends in a row failed; the last {ago} ago: {}",
                self.failed_in_a_row, last.reason
            )
        } else {
            format!(
                "{IN_A_ROW} sends in a row failed, and {} of the {IN_A_ROW} in a row that clear it went \
                 out since; the last failure {ago} ago: {}",
                self.sent_in_a_row, last.reason
            )
        };
        Some(ControlPlaneErrorInfo {
            code: SENDS_FAILING.to_string(),
            message,
        })
    }

    /// `extensions.sends`: the state, the counts since the node started, the runs, and the last send
    /// that went out and the last that failed, by how long ago (as `extensions.ai_runtime` says it).
    pub fn status(&self, now: Instant) -> Value {
        let ms_ago = |at: Instant| now.saturating_duration_since(at).as_millis() as u64;
        json!({
            "state": if self.failing { "failing" } else { "ok" },
            "sent": self.sent,
            "failed": self.failed,
            "sent_in_a_row": self.sent_in_a_row,
            "failed_in_a_row": self.failed_in_a_row,
            "last_sent_ms_ago": self.last_sent.map(ms_ago),
            "last_failed_ms_ago": self.last_failure.as_ref().map(|failure| ms_ago(failure.at)),
            "last_failure": self.last_failure.as_ref().map(|failure| json!({
                "reason": failure.reason,
                "trace_id": failure.trace_id,
            })),
        })
    }
}

/// A failure's reason as the status keeps it: on one line, at most `REASON_MAX_CHARS` characters.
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
        let mut sends = Sends::default();
        assert!(!sends.failed(start, "smtp 535 authentication failed", Some("t-1")));
        assert!(!sends.failed(start + S, "smtp 535 authentication failed", Some("t-2")));
        assert!(sends.problem(start + S).is_none());
        assert!(sends.failed(start + 2 * S, "smtp 535 authentication failed", Some("t-3")));
        assert!(sends.failing);
        let problem = sends.problem(start + 16 * S).unwrap();
        assert_eq!(problem.code, SENDS_FAILING);
        assert_eq!(
            problem.message,
            "3 sends in a row failed; the last 14 s ago: smtp 535 authentication failed"
        );

        assert!(!sends.went(start + 20 * S));
        assert!(!sends.went(start + 21 * S));
        let recovering = sends.problem(start + 22 * S).unwrap();
        assert!(
            recovering
                .message
                .contains("2 of the 3 in a row that clear it went out since"),
            "{}",
            recovering.message
        );
        assert!(sends.went(start + 22 * S));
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
    fn a_send_between_failures_starts_the_run_again() {
        // Two that fail, one that goes, two that fail, one that goes: never three in a row.
        let now = Instant::now();
        let mut sends = Sends::default();
        for _ in 0..2 {
            assert!(!sends.failed(now, "timeout", None));
            assert!(!sends.failed(now, "timeout", None));
            assert!(!sends.went(now));
        }
        assert!(!sends.failing);
        assert_eq!(sends.status(now)["failed"], 4);
        assert_eq!(sends.status(now)["state"], "ok");
    }

    #[test]
    fn a_failure_while_recovering_keeps_the_mark() {
        let now = Instant::now();
        let mut sends = Sends::default();
        for _ in 0..3 {
            sends.failed(now, "unreachable", None);
        }
        sends.went(now);
        sends.went(now);
        assert!(!sends.failed(now, "unreachable", None));
        assert!(sends.failing);
        assert!(!sends.went(now));
        assert!(!sends.went(now));
        assert!(sends.went(now));
        assert!(!sends.failing);
    }

    #[test]
    fn a_new_instance_clears_the_mark_and_keeps_the_counts() {
        let now = Instant::now();
        let mut sends = Sends::default();
        for _ in 0..4 {
            sends.failed(now, "auth failed", Some("t-9"));
        }
        assert!(sends.failing);
        sends.new_instance();
        assert!(!sends.failing);
        assert!(sends.problem(now).is_none());
        let status = sends.status(now);
        assert_eq!(status["failed"], 4);
        assert_eq!(status["failed_in_a_row"], 0);
        assert_eq!(status["last_failure"]["reason"], "auth failed");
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
    fn a_node_that_never_sent_reads_ok_with_nothing_last() {
        let status = Sends::default().status(Instant::now());
        assert_eq!(status["state"], "ok");
        assert_eq!(status["sent"], 0);
        assert!(status["last_sent_ms_ago"].is_null());
        assert!(status["last_failure"].is_null());
    }
}
