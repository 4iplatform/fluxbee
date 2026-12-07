//! The node's stop (docs/io/io-skeleton-v1.md §4, row 12; FINDINGS A-454): it takes nothing new, and
//! what it has in hand ends first, 20 s at most: an arrival being taken, a window, a message waiting to
//! be sent or to go again. A node that ended at once would take with it an answer half sent, or leave a
//! mail unmarked that comes again at its next start.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::timeout;

/// How long what is in hand is waited for. SY.admin waits 30 s for a node's restart.
pub(crate) const STOP_LIMIT: Duration = Duration::from_secs(20);
/// How long, past it, what is still in hand has to be given back to its sender.
const GIVE_BACK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Working,
    /// Nothing new is taken; what is in hand ends.
    Ending,
    /// The time is over; what is still in hand is given back.
    Over,
}

/// The node's stop, as its loops see it, and what they have in hand. Its clones are one.
#[derive(Debug, Clone)]
pub(crate) struct Stop {
    phase: Arc<watch::Sender<Phase>>,
    in_hand: Arc<watch::Sender<usize>>,
}

/// One thing in hand, until it is dropped.
#[derive(Debug)]
pub(crate) struct Held(Arc<watch::Sender<usize>>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.send_modify(|held| *held -= 1);
    }
}

impl Stop {
    pub fn new() -> Self {
        Self {
            phase: Arc::new(watch::Sender::new(Phase::Working)),
            in_hand: Arc::new(watch::Sender::new(0)),
        }
    }

    /// Takes something new in hand; `None` once the node is stopping.
    pub fn take(&self) -> Option<Held> {
        // In hand before the look: a stop that begins in between waits for it.
        let held = self.hold();
        (*self.phase.borrow() == Phase::Working).then_some(held)
    }

    /// Holds what follows from something in hand, also while the node is stopping.
    pub fn hold(&self) -> Held {
        self.in_hand.send_modify(|held| *held += 1);
        Held(Arc::clone(&self.in_hand))
    }

    /// Returns once the node is stopping.
    pub async fn begun(&self) {
        let mut phase = self.phase.subscribe();
        // It fails only with its sender gone, and `self` holds it.
        let _ = phase.wait_for(|phase| *phase != Phase::Working).await;
    }

    /// Whether the stop's time is over.
    pub fn is_over(&self) -> bool {
        *self.phase.borrow() == Phase::Over
    }

    /// Returns once the stop's time is over.
    pub async fn over(&self) {
        let mut phase = self.phase.subscribe();
        let _ = phase.wait_for(|phase| *phase == Phase::Over).await;
    }

    /// Stops the node's work: nothing new is taken, and what is in hand ends, within `limit`. How many
    /// things were still in hand then, and so were given back.
    pub async fn run(&self, limit: Duration) -> usize {
        self.phase.send_replace(Phase::Ending);
        if timeout(limit, self.empty()).await.is_ok() {
            return 0;
        }
        let left = *self.in_hand.borrow();
        self.phase.send_replace(Phase::Over);
        let _ = timeout(GIVE_BACK, self.empty()).await;
        left
    }

    async fn empty(&self) {
        let mut in_hand = self.in_hand.subscribe();
        let _ = in_hand.wait_for(|held| *held == 0).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_stop_takes_nothing_new_and_waits_for_what_is_in_hand() {
        let stop = Stop::new();
        let held = stop.take().expect("the node works");
        let stopping = tokio::spawn({
            let stop = stop.clone();
            async move { stop.run(Duration::from_secs(10)).await }
        });
        while stop.take().is_some() {
            tokio::task::yield_now().await;
        }
        let follows = stop.hold();
        drop(held);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!stopping.is_finished(), "what follows is waited for too");
        drop(follows);
        assert_eq!(stopping.await.expect("the stop"), 0);
        assert!(!stop.is_over());
    }

    #[tokio::test]
    async fn past_its_time_what_is_in_hand_is_given_back() {
        let stop = Stop::new();
        let held = stop.take().expect("the node works");
        let worker = tokio::spawn({
            let stop = stop.clone();
            async move {
                stop.over().await;
                drop(held);
            }
        });
        assert_eq!(stop.run(Duration::from_millis(20)).await, 1);
        assert!(stop.is_over());
        worker.await.expect("the worker");
    }
}
