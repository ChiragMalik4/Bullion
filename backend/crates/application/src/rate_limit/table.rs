use std::collections::{HashMap, VecDeque};
use std::mem::size_of;

use domain::policy::{LIMITER_SHARED_FACTOR, Limit};

/// A random fingerprint of a network, an email address or a user. It takes the same space for
/// each, and keeps personal data out of the table.
pub(super) type Key = [u64; 2];

/// Nanoseconds of the monotonic clock.
pub(super) type Moment = u64;

/// No entry.
const NONE: u32 = u32::MAX;

/// The recent events of many keys, in a fixed amount of memory.
///
/// **An entry leaves only when none of its events counts any more.** If there is no room for a
/// new key, it shares one allowance with all other new keys. Dropping an old entry instead
/// would let an attacker lift a restriction by filling the table.
pub(super) struct Table {
    limit: usize,
    period: Moment,
    capacity: usize,
    places: HashMap<Key, u32>,
    entries: Vec<Entry>,
    unused: Vec<u32>,
    /// The entries form a list, ordered by their latest event. As every event counts equally
    /// long, the oldest is always the first one to leave.
    oldest: u32,
    newest: u32,
    shared: VecDeque<Moment>,
}

struct Entry {
    key: Key,
    /// In order of time, with room for exactly `limit`.
    events: VecDeque<Moment>,
    older: u32,
    newer: u32,
}

/// Where an event was recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Entry {
        /// The event that had to make room for it.
        replaced: Option<Moment>,
    },
    Shared,
}

pub(super) const fn nanoseconds(duration: time::Duration) -> Moment {
    duration.unsigned_abs().as_nanos() as Moment
}

/// More than a full table can ever use, including the moment in which a collection moves to a
/// larger allocation: a vector then holds at most three times, and a hash table four times,
/// what its content needs.
pub(super) const fn most_bytes(limit: usize, capacity: usize) -> usize {
    /// What an allocator may add to one allocation.
    const ALLOCATION: usize = 32;
    let slot = size_of::<(Key, u32)>() + 1;
    let events = limit * size_of::<Moment>() + ALLOCATION;
    let entry = 3 * (size_of::<Entry>() + size_of::<u32>()) + 4 * slot + events;
    let shared = 3 * limit * LIMITER_SHARED_FACTOR * size_of::<Moment>();
    size_of::<Table>() + capacity * entry + shared
}

impl Table {
    pub fn new(limit: Limit, capacity: usize) -> Self {
        Self {
            limit: limit.count,
            period: nanoseconds(limit.period),
            capacity,
            places: HashMap::new(),
            entries: Vec::new(),
            unused: Vec::new(),
            oldest: NONE,
            newest: NONE,
            shared: VecDeque::new(),
        }
    }

    /// Removes everything that no longer counts. Must come before the other calls.
    pub fn expire(&mut self, now: Moment) {
        while let Some(entry) = self.entries.get(self.oldest as usize) {
            let latest = entry.events.back().copied();
            if latest.is_some_and(|latest| self.counts(latest, now)) {
                break;
            }
            self.remove(self.oldest);
        }
        let period = self.period;
        drop_while(&mut self.shared, |event| now - event >= period);
    }

    /// How long this key has to wait, or `None` if it need not.
    pub fn wait(&mut self, key: &Key, now: Moment) -> Option<Moment> {
        self.refresh(key, now);
        let (events, limit) = match self.entry(key) {
            Some(entry) => (&entry.events, self.limit),
            None if self.is_full() => (&self.shared, self.limit * LIMITER_SHARED_FACTOR),
            None => return None,
        };
        let first = events.front().filter(|_| events.len() >= limit)?;
        Some(first + self.period - now)
    }

    /// The same for a table without a shared allowance: a key for which there is no room never
    /// waits.
    pub fn wait_alone(&mut self, key: &Key, now: Moment) -> Option<Moment> {
        self.refresh(key, now);
        self.entry(key)?;
        self.wait(key, now)
    }

    /// How many events of this key count, or `None` if there is no room to know.
    pub fn count(&mut self, key: &Key, now: Moment) -> Option<usize> {
        self.refresh(key, now);
        match self.entry(key) {
            Some(entry) => Some(entry.events.len()),
            None => (!self.is_full()).then_some(0),
        }
    }

    /// Records an event that [`wait`](Self::wait) allowed at the same moment.
    pub fn record(&mut self, key: Key, now: Moment) -> Place {
        self.record_latest(key, now).unwrap_or_else(|| {
            self.shared.push_back(now);
            Place::Shared
        })
    }

    /// Records an event even if the limit is reached. It then replaces the oldest one of this
    /// key. `None` if there is no room for the key.
    pub fn record_latest(&mut self, key: Key, now: Moment) -> Option<Place> {
        let place = match self.places.get(&key) {
            Some(place) => *place,
            None if self.is_full() => return None,
            None => self.insert(key),
        };
        self.unlink(place);
        self.link_newest(place);
        let events = &mut self.entries[place as usize].events;
        let is_used_up = events.len() >= self.limit;
        let replaced = if is_used_up { events.pop_front() } else { None };
        events.push_back(now);
        Some(Place::Entry { replaced })
    }

    /// Takes back an event, and brings back the one that it replaced. The place of the entry in
    /// the list may then be too late, so it can stay longer than needed, but never leave too
    /// early.
    pub fn forget(&mut self, key: &Key, place: Place, moment: Moment) {
        let Place::Entry { replaced } = place else {
            remove_one(&mut self.shared, moment);
            return;
        };
        let Some(place) = self.places.get(key).copied() else {
            return;
        };
        let events = &mut self.entries[place as usize].events;
        if !remove_one(events, moment) {
            return;
        }
        if let Some(replaced) = replaced {
            let (Ok(index) | Err(index)) = events.binary_search(&replaced);
            events.insert(index, replaced);
        }
        if events.is_empty() {
            self.remove(place);
        }
    }

    pub fn is_full(&self) -> bool {
        self.places.len() >= self.capacity
    }

    fn counts(&self, event: Moment, now: Moment) -> bool {
        now - event < self.period
    }

    fn entry(&self, key: &Key) -> Option<&Entry> {
        self.entries.get(*self.places.get(key)? as usize)
    }

    /// Leaves only the events of this key that still count.
    fn refresh(&mut self, key: &Key, now: Moment) {
        let Some(place) = self.places.get(key).copied() else {
            return;
        };
        let period = self.period;
        let entry = &mut self.entries[place as usize];
        drop_while(&mut entry.events, |event| now - event >= period);
        if entry.events.is_empty() {
            self.remove(place);
        }
    }

    /// The caller has checked that there is room.
    fn insert(&mut self, key: Key) -> u32 {
        let entry = Entry {
            key,
            events: VecDeque::with_capacity(self.limit),
            older: NONE,
            newer: NONE,
        };
        let place = match self.unused.pop() {
            Some(place) => {
                self.entries[place as usize] = entry;
                place
            }
            None => {
                self.entries.push(entry);
                self.entries.len() as u32 - 1
            }
        };
        self.places.insert(key, place);
        self.link_newest(place);
        place
    }

    fn remove(&mut self, place: u32) {
        self.unlink(place);
        let entry = &mut self.entries[place as usize];
        // Also returns the memory.
        entry.events = VecDeque::new();
        self.places.remove(&entry.key);
        self.unused.push(place);
    }

    fn unlink(&mut self, place: u32) {
        let Entry { older, newer, .. } = self.entries[place as usize];
        match older {
            NONE => self.oldest = newer,
            older => self.entries[older as usize].newer = newer,
        }
        match newer {
            NONE => self.newest = older,
            newer => self.entries[newer as usize].older = older,
        }
    }

    fn link_newest(&mut self, place: u32) {
        let older = self.newest;
        let entry = &mut self.entries[place as usize];
        (entry.older, entry.newer) = (older, NONE);
        match older {
            NONE => self.oldest = place,
            older => self.entries[older as usize].newer = place,
        }
        self.newest = place;
    }

    /// The memory of the collections as they are now.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        // The map has room for 7 of 8 slots.
        let slots = self.places.capacity().div_ceil(7) * 8;
        let events = self.entries.iter().map(|e| e.events.capacity());
        size_of::<Self>()
            + slots * (size_of::<(Key, u32)>() + 1)
            + self.entries.capacity() * size_of::<Entry>()
            + self.unused.capacity() * size_of::<u32>()
            + (events.sum::<usize>() + self.shared.capacity()) * size_of::<Moment>()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.places.len()
    }
}

fn drop_while(events: &mut VecDeque<Moment>, is_over: impl Fn(Moment) -> bool) {
    while events.front().is_some_and(|event| is_over(*event)) {
        events.pop_front();
    }
}

/// Whether there was such an event.
fn remove_one(events: &mut VecDeque<Moment>, moment: Moment) -> bool {
    let found = events.binary_search(&moment);
    found.is_ok_and(|index| events.remove(index).is_some())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use time::Duration;

    use super::*;

    const ENTRY: Place = Place::Entry { replaced: None };
    const SECOND: Moment = 1_000_000_000;

    fn table(count: usize, seconds: i64, capacity: usize) -> Table {
        let period = Duration::seconds(seconds);
        Table::new(Limit { count, period }, capacity)
    }

    /// Asks and, if allowed, records.
    fn ask(table: &mut Table, key: u64, now: Moment) -> bool {
        table.expire(now);
        let allowed = table.wait(&[key, 0], now).is_none();
        if allowed {
            table.record([key, 0], now);
        }
        allowed
    }

    /// Follows the list in both directions.
    fn assert_consistent(table: &Table) {
        let (mut place, mut before, mut seen) = (table.oldest, NONE, HashSet::new());
        while place != NONE {
            let entry = &table.entries[place as usize];
            assert_eq!(entry.older, before);
            assert_eq!(table.places[&entry.key], place);
            assert!(!entry.events.is_empty() && entry.events.iter().is_sorted());
            assert!(entry.events.capacity() <= table.limit.max(4));
            assert!(seen.insert(place), "a loop");
            (before, place) = (place, entry.newer);
        }
        assert_eq!(table.newest, before);
        assert_eq!(seen.len(), table.places.len());
        assert_eq!(seen.len() + table.unused.len(), table.entries.len());
        assert!(table.places.len() <= table.capacity);
    }

    #[test]
    fn the_window_slides_and_a_refusal_costs_nothing() {
        let mut table = table(2, 10, 8);
        assert!(ask(&mut table, 1, 0));
        assert!(ask(&mut table, 1, 4 * SECOND));
        for now in [4 * SECOND, 9 * SECOND, 10 * SECOND - 1] {
            assert!(!ask(&mut table, 1, now));
            assert_eq!(table.wait(&[1, 0], now), Some(10 * SECOND - now));
        }
        assert!(ask(&mut table, 1, 10 * SECOND));
        // The second event still counts, so there is no fresh start.
        assert!(!ask(&mut table, 1, 10 * SECOND));
        assert!(!ask(&mut table, 1, 14 * SECOND - 1));
        assert!(ask(&mut table, 1, 14 * SECOND));
        assert_consistent(&table);
    }

    /// Compares with a simple implementation that never forgets anything.
    #[test]
    fn agrees_with_a_simple_model() {
        let (capacity, limit, period) = (6, 3, 20);
        let mut table = table(limit, 1, capacity);
        table.period = period;
        let mut accepted: Vec<(u64, Moment, bool)> = Vec::new();
        let mut now = 0;
        let mut state = 7_u64;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) % below
        };
        let mut shared_used = 0;
        for _ in 0..50_000 {
            now += random(3);
            let key = random(12);
            let live = |at: Moment| now - at < period;
            accepted.retain(|(_, at, _)| live(*at));
            let of_key = accepted
                .iter()
                .filter(|(k, _, shared)| *k == key && !shared);
            let known: HashSet<_> = accepted.iter().filter(|a| !a.2).map(|a| a.0).collect();
            let uses_shared = !known.contains(&key) && known.len() >= capacity;
            let expected = if uses_shared {
                accepted.iter().filter(|a| a.2).count() < limit * LIMITER_SHARED_FACTOR
            } else {
                of_key.count() < limit
            };
            assert_eq!(ask(&mut table, key, now), expected);
            if expected {
                accepted.push((key, now, uses_shared));
                shared_used += usize::from(uses_shared);
            }
        }
        assert!(shared_used > 100, "the table was hardly ever full");
        assert_consistent(&table);
    }

    #[test]
    fn a_full_table_keeps_its_entries_and_limits_all_new_keys_together() {
        let mut table = table(2, 10, 3);
        for key in [1, 1, 2, 3] {
            assert!(ask(&mut table, key, 0));
        }
        let accepted = (100..200).filter(|key| ask(&mut table, *key, SECOND));
        assert_eq!(accepted.count(), 20);
        // Known keys are not affected in either direction.
        assert!(!ask(&mut table, 1, SECOND));
        assert!(ask(&mut table, 2, SECOND));
        assert_eq!(table.len(), 3);
        assert_eq!(table.wait(&[500, 0], 2 * SECOND), Some(9 * SECOND));
        // Two entries leave. The first new keys take their places, and the rest wait for the
        // shared events, which are a second younger.
        assert!(ask(&mut table, 500, 10 * SECOND));
        assert!(ask(&mut table, 501, 10 * SECOND));
        assert!(!ask(&mut table, 502, 10 * SECOND));
        assert!(ask(&mut table, 502, 11 * SECOND));
        assert_consistent(&table);
    }

    #[test]
    fn a_forgotten_event_does_not_count() {
        let mut table = table(2, 10, 1);
        assert!(ask(&mut table, 1, 0) && ask(&mut table, 1, 1));
        table.forget(&[1, 0], ENTRY, 1);
        assert!(ask(&mut table, 1, 2) && !ask(&mut table, 1, 3));
        // Neither another moment nor an unknown key changes anything.
        table.forget(&[1, 0], ENTRY, 1);
        table.forget(&[2, 0], ENTRY, 0);
        assert!(!ask(&mut table, 1, 3));
        assert!(ask(&mut table, 2, 4));
        table.forget(&[2, 0], Place::Shared, 4);
        assert!(table.shared.is_empty());
        table.forget(&[1, 0], ENTRY, 0);
        table.forget(&[1, 0], ENTRY, 2);
        assert_eq!(table.len(), 0);
        assert_consistent(&table);
    }

    #[test]
    fn the_latest_events_can_replace_older_ones() {
        let mut table = table(3, 10, 1);
        for now in 0_u64..5 {
            let replaced = now.checked_sub(3);
            let place = table.record_latest([1, 0], now);
            assert_eq!(place, Some(Place::Entry { replaced }));
        }
        assert_eq!(table.record_latest([2, 0], 5), None);
        assert_eq!(table.count(&[1, 0], 5), Some(3));
        assert_eq!(table.count(&[2, 0], 5), None);
        // Taking the last two back brings back what they replaced, in any order.
        table.forget(&[1, 0], Place::Entry { replaced: Some(0) }, 3);
        table.forget(&[1, 0], Place::Entry { replaced: Some(1) }, 4);
        assert_eq!(table.entries[0].events, [0, 1, 2]);
        assert_consistent(&table);
        assert_eq!(table.record([1, 0], 3), Place::Entry { replaced: Some(0) });
        assert_eq!(table.count(&[1, 0], 10 * SECOND + 2), Some(1));
        table.record([1, 0], 10 * SECOND + 2);
        table.forget(&[1, 0], ENTRY, 10 * SECOND + 2);
        assert_eq!(table.count(&[1, 0], 10 * SECOND + 2), Some(1));
        assert_eq!(table.count(&[1, 0], 10 * SECOND + 3), Some(0));
        assert_eq!(table.count(&[2, 0], 10 * SECOND + 3), Some(0));
    }
}
