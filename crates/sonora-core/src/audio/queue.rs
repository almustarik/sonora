//! The play queue: pure state, no audio.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// One entry. `uid` stays unique even when the same track is queued twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QueueItem {
    pub uid: u64,
    pub track_id: i64,
    /// Place in the unshuffled order.
    #[serde(skip)]
    rank: usize,
}

#[derive(Debug, Default)]
pub struct Queue {
    /// Always in play order.
    items: Vec<QueueItem>,
    current: Option<usize>,
    repeat: Repeat,
    shuffle: bool,
    next_uid: u64,
}

impl Queue {
    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    pub fn current(&self) -> Option<QueueItem> {
        self.current.map(|i| self.items[i])
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    fn make(&mut self, track_id: i64, rank: usize) -> QueueItem {
        self.next_uid += 1;
        QueueItem {
            uid: self.next_uid,
            track_id,
            rank,
        }
    }

    /// Replaces the queue and starts at `start`. With shuffle on and no explicit start, the
    /// first track is random too.
    pub fn replace(&mut self, track_ids: &[i64], start: Option<usize>) {
        self.items = Vec::with_capacity(track_ids.len());
        for (rank, &id) in track_ids.iter().enumerate() {
            let item = self.make(id, rank);
            self.items.push(item);
        }
        self.current = match (self.items.len(), start) {
            (0, _) => None,
            (len, Some(i)) => Some(i.min(len - 1)),
            (len, None) if self.shuffle => Some(fastrand::usize(..len)),
            _ => Some(0),
        };
        if self.shuffle {
            self.shuffle_around_current();
        }
    }

    fn shuffle_around_current(&mut self) {
        let from = match self.current {
            Some(i) => {
                self.items.swap(0, i);
                self.current = Some(0);
                1
            }
            None => 0,
        };
        fastrand::shuffle(&mut self.items[from..]);
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if self.shuffle == on {
            return;
        }
        self.shuffle = on;
        if on {
            self.shuffle_around_current();
        } else {
            let uid = self.current().map(|c| c.uid);
            self.items.sort_by_key(|i| i.rank);
            self.current = uid.and_then(|u| self.index_of(u));
        }
    }

    /// Sets the shuffle flag without touching the order, for a queue saved while shuffled.
    pub fn adopt_shuffle(&mut self, on: bool) {
        self.shuffle = on;
    }

    fn index_of(&self, uid: u64) -> Option<usize> {
        self.items.iter().position(|i| i.uid == uid)
    }

    /// What plays when the current track ends on its own.
    pub fn upcoming(&self) -> Option<usize> {
        self.upcoming_after(self.current?)
    }

    pub fn upcoming_after(&self, current: usize) -> Option<usize> {
        match self.repeat {
            Repeat::One => Some(current),
            _ if current + 1 < self.items.len() => Some(current + 1),
            Repeat::All => Some(0),
            Repeat::Off => None,
        }
    }

    /// What plays when the listener presses Next: like [`Self::upcoming`], but never repeats one.
    pub fn following(&self) -> Option<usize> {
        self.following_after(self.current?)
    }

    pub fn following_after(&self, current: usize) -> Option<usize> {
        match self.repeat {
            _ if current + 1 < self.items.len() => Some(current + 1),
            Repeat::Off => None,
            _ => Some(0),
        }
    }

    pub fn preceding(&self) -> Option<usize> {
        match (self.current?, self.repeat) {
            (0, Repeat::All) => Some(self.items.len() - 1),
            (0, _) => None,
            (i, _) => Some(i - 1),
        }
    }

    pub fn go_to(&mut self, index: usize) -> Option<QueueItem> {
        let item = *self.items.get(index)?;
        self.current = Some(index);
        Some(item)
    }

    pub fn go_to_uid(&mut self, uid: u64) -> Option<QueueItem> {
        self.go_to(self.index_of(uid)?)
    }

    /// Inserts directly after the current track, keeping the given order.
    pub fn play_next(&mut self, track_ids: &[i64]) {
        let (at, rank) = match self.current {
            Some(i) => (i + 1, self.items[i].rank + 1),
            None => (0, 0),
        };
        for item in &mut self.items {
            if item.rank >= rank {
                item.rank += track_ids.len();
            }
        }
        let new: Vec<_> = track_ids
            .iter()
            .enumerate()
            .map(|(n, &id)| self.make(id, rank + n))
            .collect();
        self.items.splice(at..at, new);
        self.current = self.current.or((!self.items.is_empty()).then_some(0));
    }

    pub fn append(&mut self, track_ids: &[i64]) {
        let base = self.items.len();
        for (n, &id) in track_ids.iter().enumerate() {
            let item = self.make(id, base + n);
            self.items.push(item);
        }
        self.current = self.current.or((!self.items.is_empty()).then_some(0));
    }

    /// Removes an entry. Returns `true` when it was the current one; the entry that followed it
    /// then becomes current (or none, if it was last).
    pub fn remove(&mut self, uid: u64) -> bool {
        let Some(index) = self.index_of(uid) else {
            return false;
        };
        let removed = self.items.remove(index);
        for item in &mut self.items {
            if item.rank > removed.rank {
                item.rank -= 1;
            }
        }
        match self.current {
            Some(c) if index < c => self.current = Some(c - 1),
            Some(c) if index == c => {
                self.current = (c < self.items.len()).then_some(c);
                return true;
            }
            _ => {}
        }
        false
    }

    /// Moves an entry to `to` in play order.
    pub fn reorder(&mut self, uid: u64, to: usize) {
        let Some(from) = self.index_of(uid) else {
            return;
        };
        let playing = self.current().map(|c| c.uid);
        let item = self.items.remove(from);
        self.items.insert(to.min(self.items.len()), item);
        if !self.shuffle {
            for (rank, item) in self.items.iter_mut().enumerate() {
                item.rank = rank;
            }
        }
        self.current = playing.and_then(|u| self.index_of(u));
    }

    /// Drops everything except the current track.
    pub fn clear_others(&mut self) {
        self.items = self
            .current()
            .into_iter()
            .map(|i| QueueItem { rank: 0, ..i })
            .collect();
        self.current = (!self.items.is_empty()).then_some(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(q: &Queue) -> Vec<i64> {
        q.items().iter().map(|i| i.track_id).collect()
    }

    fn queue(n: i64, start: usize) -> Queue {
        let mut q = Queue::default();
        q.replace(&(0..n).collect::<Vec<_>>(), Some(start));
        q
    }

    #[test]
    fn repeat_modes_decide_what_follows() {
        let mut q = queue(3, 2);
        assert_eq!((q.upcoming(), q.following()), (None, None));
        q.set_repeat(Repeat::All);
        assert_eq!((q.upcoming(), q.following()), (Some(0), Some(0)));
        q.set_repeat(Repeat::One);
        assert_eq!((q.upcoming(), q.following()), (Some(2), Some(0)));
    }

    #[test]
    fn shuffle_keeps_the_current_track_and_restores_order() {
        let mut q = queue(200, 50);
        q.set_shuffle(true);
        assert_eq!(q.current().unwrap().track_id, 50);
        assert_eq!(q.current_index(), Some(0));
        assert_ne!(ids(&q), (0..200).collect::<Vec<_>>());
        let mut sorted = ids(&q);
        sorted.sort();
        assert_eq!(sorted, (0..200).collect::<Vec<_>>());
        q.set_shuffle(false);
        assert_eq!(ids(&q), (0..200).collect::<Vec<_>>());
        assert_eq!(q.current_index(), Some(50));
    }

    #[test]
    fn play_next_while_shuffled_lands_after_current_in_both_orders() {
        let mut q = queue(5, 2);
        q.set_shuffle(true);
        q.play_next(&[90, 91]);
        assert_eq!(&ids(&q)[..3], &[2, 90, 91]);
        q.set_shuffle(false);
        assert_eq!(ids(&q), [0, 1, 2, 90, 91, 3, 4]);
    }

    #[test]
    fn removing_keeps_the_cursor_on_the_right_track() {
        let mut q = queue(4, 2);
        let uid = |q: &Queue, i: usize| q.items()[i].uid;
        assert!(!q.remove(uid(&q, 0)));
        assert_eq!(q.current().unwrap().track_id, 2);
        assert!(q.remove(uid(&q, 1)));
        assert_eq!(q.current().unwrap().track_id, 3);
        assert!(q.remove(uid(&q, 1)));
        assert_eq!(q.current(), None);
    }

    #[test]
    fn reorder_follows_the_playing_track() {
        let mut q = queue(4, 1);
        let uid = q.items()[1].uid;
        q.reorder(uid, 3);
        assert_eq!(ids(&q), [0, 2, 3, 1]);
        assert_eq!(q.current_index(), Some(3));
    }

    #[test]
    fn clearing_keeps_only_the_current_track() {
        let mut q = queue(4, 1);
        q.clear_others();
        assert_eq!(ids(&q), [1]);
        q.append(&[7]);
        assert_eq!(q.following(), Some(1));
    }
}
