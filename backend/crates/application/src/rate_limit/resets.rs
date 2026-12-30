//! What one network can do to the reset of one user's password (M6-1, ADR-0010). Whoever knows
//! an address could otherwise use up everything that its user has in a day.
//!
//! This never replaces the limits of the user, which are in the database. A pair of user and
//! network for which there is no room has only those: a shared allowance, as in the other
//! tables, would let an attacker stop the resets of everybody.

use std::sync::Arc;

use domain::UserId;
use domain::policy::{
    LIMITER_KEYS_PER_RESET, RESET_EMAILS_PER_NETWORK, WRONG_RESET_CODES_PER_NETWORK,
};

use super::table::{Key, Moment, Place, Table, most_bytes};
use super::{ClientNetwork, NetworkTables, RateLimiter};
use crate::ports::{CommitError, Work};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetEvent {
    /// An email with a code for a new password.
    Email,
    /// A code that was compared and is wrong.
    WrongCode,
}

/// The tables for one version of IP.
pub(super) const MOST_BYTES: usize =
    most_bytes(RESET_EMAILS_PER_NETWORK.count, LIMITER_KEYS_PER_RESET)
        + most_bytes(WRONG_RESET_CODES_PER_NETWORK.count, LIMITER_KEYS_PER_RESET);

impl NetworkTables {
    const fn resets(&mut self, event: ResetEvent) -> &mut Table {
        match event {
            ResetEvent::Email => &mut self.reset_emails,
            ResetEvent::WrongCode => &mut self.wrong_reset_codes,
        }
    }
}

impl RateLimiter {
    /// How many events count now, or `None` if there is no room to know.
    #[cfg(test)]
    pub fn resets(&self, client: ClientNetwork, user: UserId, event: ResetEvent) -> Option<usize> {
        let key = self.key((client, user));
        let mut tables = self.lock();
        let now = tables.now;
        tables.of(client).resets(event).count(&key, now)
    }

    /// Whether this network may cause another event for this user. Ask only about users who
    /// exist, and only while they are locked, so that nobody can count in between. The answer
    /// must never become visible.
    pub fn allows_reset(&self, client: ClientNetwork, user: UserId, event: ResetEvent) -> bool {
        let key = self.key((client, user));
        let mut tables = self.lock();
        let now = tables.now;
        let table = tables.of(client).resets(event);
        table.wait_alone(&key, now).is_none()
    }

    /// Counts an event before it is stored.
    pub fn count_reset(
        self: &Arc<Self>,
        client: ClientNetwork,
        user: UserId,
        event: ResetEvent,
    ) -> CountedReset {
        let key = self.key((client, user));
        let mut tables = self.lock();
        let moment = tables.now;
        let place = tables.of(client).resets(event).record_latest(key, moment);
        drop(tables);
        CountedReset {
            limiter: self.clone(),
            client,
            event,
            key,
            moment,
            place,
        }
    }
}

/// An event that is counted. **Dropping it takes it back,** because nothing was stored then:
/// the transaction failed, or whoever held both was cancelled or panicked.
#[must_use = "dropping it takes the event back"]
pub struct CountedReset {
    limiter: Arc<RateLimiter>,
    client: ClientNetwork,
    event: ResetEvent,
    key: Key,
    moment: Moment,
    /// `None` if there was no room, and once the commit has begun.
    place: Option<Place>,
}

impl CountedReset {
    /// Commits what was counted. From its beginning on, the event stays counted, whatever
    /// happens to the task, unless PostgreSQL certainly stored nothing.
    pub async fn commit(
        mut self,
        commit: Work<Result<(), CommitError>>,
    ) -> Result<(), CommitError> {
        let place = self.place.take();
        let committed = commit.await;
        if committed == Err(CommitError::RolledBack) {
            self.place = place;
        }
        committed
    }
}

impl Drop for CountedReset {
    fn drop(&mut self) {
        if let Some(place) = self.place {
            let mut tables = self.limiter.lock();
            let table = tables.of(self.client).resets(self.event);
            table.forget(&self.key, place, self.moment);
        }
    }
}
