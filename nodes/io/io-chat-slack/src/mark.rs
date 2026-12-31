//! How far the node took a DM (docs/io/io-slack-v1.md §2 items 11 and 13, §9): its mark is the last
//! message at or before which every message is settled, so what is read again after it loses
//! nothing. A message is owed from the moment the node hands it to the skeleton until its window's
//! word comes: settled when its message reached the ED, or never will. The mark does not pass a
//! message that is owed; one settled beyond an owed one waits, done, until the mark reaches it.

use std::collections::BTreeSet;

use crate::ts::Ts;

/// A DM's progress.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    mark: Option<Ts>,
    owed: BTreeSet<Ts>,
    done: BTreeSet<Ts>,
}

impl Progress {
    /// With this mark, and nothing owed.
    pub fn at(mark: Option<Ts>) -> Self {
        Self {
            mark,
            ..Self::default()
        }
    }

    /// A message as the store kept it: owed, or done beyond an owed one.
    pub fn restore(&mut self, ts: Ts, done: bool) {
        if self.before_mark(&ts) {
            return;
        }
        if done {
            self.done.insert(ts);
        } else {
            self.owed.insert(ts);
        }
    }

    pub fn mark(&self) -> Option<&Ts> {
        self.mark.as_ref()
    }

    /// Whether a message is settled: it is not handed again.
    pub fn settled(&self, ts: &Ts) -> bool {
        self.before_mark(ts) || self.done.contains(ts)
    }

    /// A message handed to the skeleton, or one that waits to be handed again.
    pub fn owe(&mut self, ts: &Ts) {
        if !self.settled(ts) {
            self.owed.insert(ts.clone());
        }
    }

    /// A message that reached the ED, that never will, or that the node leaves alone. The mark
    /// moves up to the last settled message with nothing owed before it.
    pub fn settle(&mut self, ts: &Ts) {
        self.owed.remove(ts);
        if !self.before_mark(ts) {
            self.done.insert(ts.clone());
        }
        let owed = self.owed.first().cloned();
        while let Some(next) = self.done.first().cloned() {
            if owed.as_ref().is_some_and(|owed| &next > owed) {
                break;
            }
            self.done.remove(&next);
            self.mark = Some(next);
        }
    }

    /// The messages owed, oldest first.
    pub fn owed(&self) -> impl Iterator<Item = &Ts> {
        self.owed.iter()
    }

    /// What the store keeps beside the mark: each message owed or done, with which.
    pub fn pending(&self) -> impl Iterator<Item = (&Ts, bool)> {
        self.owed
            .iter()
            .map(|ts| (ts, false))
            .chain(self.done.iter().map(|ts| (ts, true)))
    }

    fn before_mark(&self, ts: &Ts) -> bool {
        self.mark.as_ref().is_some_and(|mark| ts <= mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(n: u32) -> Ts {
        Ts::read(&format!("1700000000.{n:06}")).expect("a ts")
    }

    #[test]
    fn the_mark_moves_as_each_window_reaches_its_ed() {
        let mut dm = Progress::default();
        assert_eq!(dm.mark(), None);
        dm.owe(&ts(1));
        dm.owe(&ts(2));
        assert!(!dm.settled(&ts(1)));
        dm.settle(&ts(1));
        dm.settle(&ts(2));
        assert_eq!(dm.mark(), Some(&ts(2)));
        assert!(dm.settled(&ts(1)) && dm.settled(&ts(2)) && !dm.settled(&ts(3)));
        assert_eq!(dm.pending().count(), 0);
    }

    #[test]
    fn the_mark_does_not_pass_a_message_that_is_owed() {
        let mut dm = Progress::at(Some(ts(1)));
        dm.owe(&ts(2));
        dm.owe(&ts(3));
        dm.owe(&ts(4));
        // The later window reached the ED first: its message is done, and the mark waits.
        dm.settle(&ts(4));
        assert_eq!(dm.mark(), Some(&ts(1)));
        assert!(dm.settled(&ts(4)), "it is not handed again");
        assert!(!dm.settled(&ts(2)));
        assert_eq!(
            dm.pending().collect::<Vec<_>>(),
            vec![(&ts(2), false), (&ts(3), false), (&ts(4), true)]
        );
        dm.settle(&ts(2));
        assert_eq!(dm.mark(), Some(&ts(2)));
        dm.settle(&ts(3));
        assert_eq!(dm.mark(), Some(&ts(4)), "it reaches what was done beyond");
        assert_eq!(dm.pending().count(), 0);
    }

    #[test]
    fn a_message_left_alone_moves_the_mark_only_with_nothing_owed_before_it() {
        let mut dm = Progress::default();
        // The node's own post, with nothing owed: the mark passes it.
        dm.settle(&ts(5));
        assert_eq!(dm.mark(), Some(&ts(5)));
        dm.owe(&ts(6));
        dm.settle(&ts(7));
        assert_eq!(dm.mark(), Some(&ts(5)));
        dm.settle(&ts(6));
        assert_eq!(dm.mark(), Some(&ts(7)));
    }

    #[test]
    fn what_is_at_or_before_the_mark_is_settled_for_good() {
        let mut dm = Progress::at(Some(ts(5)));
        dm.owe(&ts(3));
        dm.settle(&ts(4));
        dm.restore(ts(2), false);
        dm.restore(ts(1), true);
        assert_eq!(dm.pending().count(), 0);
        assert_eq!(dm.mark(), Some(&ts(5)));
        assert!(dm.settled(&ts(5)));
    }

    #[test]
    fn a_progress_restored_is_the_one_kept() {
        let mut dm = Progress::at(Some(ts(1)));
        dm.owe(&ts(2));
        dm.owe(&ts(3));
        dm.settle(&ts(3));
        let mut again = Progress::at(dm.mark().cloned());
        for (ts, done) in dm.pending() {
            again.restore(ts.clone(), done);
        }
        assert_eq!(again, dm);
        assert_eq!(again.owed().collect::<Vec<_>>(), vec![&ts(2)]);
    }
}
