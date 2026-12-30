//! Limits requests and failed logins, in the memory of this server.
//!
//! A restart forgets everything, and several servers would each count for themselves: Bullion
//! must run as one instance (ADR-0010). The limits for codes and emails are in the database
//! instead, with the rules of `domain`. Only the share that one network can use up of those for
//! resets is counted here as well.

mod resets;
mod table;

use std::hash::{BuildHasher as _, Hash, RandomState};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::policy::{
    AUTH_REQUESTS, LIMITER_KEYS_PER_NETWORK_OR_EMAIL, LIMITER_KEYS_PER_RESET,
    LIMITER_KEYS_PER_USER, LIMITER_MAX_BYTES, LOGIN_DELAY_PERIOD, LOGIN_DELAYS,
    LOGIN_FAILURES_PER_EMAIL_AND_NETWORK, LOGIN_FAILURES_PER_NETWORK, Limit,
    RESET_EMAILS_PER_NETWORK, USER_REQUESTS, WRONG_RESET_CODES_PER_NETWORK,
};
use domain::{EmailAddress, UserId};
use tracing::warn;

use crate::ports::MonotonicClock;
pub use resets::{CountedReset, ResetEvent};
use table::{Key, Moment, Place, Table, most_bytes, nanoseconds};

/// Failures with one email address from anywhere: only as many as the longest delay needs.
const LOGIN_FAILURES_PER_EMAIL: Limit = Limit {
    count: LOGIN_DELAYS[0].0,
    period: LOGIN_DELAY_PERIOD,
};

/// What the whole limiter needs at most, with every table full.
const MOST_BYTES: usize = {
    let networks = AUTH_REQUESTS.count
        + LOGIN_FAILURES_PER_EMAIL_AND_NETWORK.count
        + LOGIN_FAILURES_PER_NETWORK.count;
    // Three tables for each version of IP and two for its resets, and one each for emails and
    // users.
    let per_version = most_bytes(networks, LIMITER_KEYS_PER_NETWORK_OR_EMAIL)
        + 2 * most_bytes(0, LIMITER_KEYS_PER_NETWORK_OR_EMAIL)
        + resets::MOST_BYTES;
    let emails = most_bytes(
        LOGIN_FAILURES_PER_EMAIL.count,
        LIMITER_KEYS_PER_NETWORK_OR_EMAIL,
    );
    2 * per_version + emails + most_bytes(USER_REQUESTS.count, LIMITER_KEYS_PER_USER)
};
const _: () = assert!(
    MOST_BYTES <= LIMITER_MAX_BYTES,
    "the rate limiter could use more memory than approved"
);

/// Where a request comes from: one IPv4 address, or a /64 network of IPv6, because a single
/// customer usually has at least that much.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientNetwork(Network);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Network {
    V4(u32),
    V6(u64),
}

impl ClientNetwork {
    /// The address must be that of the client, not of a proxy.
    pub fn of(address: IpAddr) -> Self {
        // An IPv4 address can also be written as an IPv6 address.
        Self(match address.to_canonical() {
            IpAddr::V4(address) => Network::V4(address.to_bits()),
            IpAddr::V6(address) => Network::V6((address.to_bits() >> 64) as u64),
        })
    }
}

/// Too many requests. The same request is accepted after this time if nobody else uses the
/// allowance first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany {
    pub retry_after: Duration,
}

/// A login that may be tried now. It counts as failed until it is
/// [forgiven](RateLimiter::forgive), also if the request is cancelled. A burst of parallel
/// guesses therefore cannot pass the limit before the first of them has failed.
#[derive(Debug)]
#[must_use = "wait for the delay before checking the password"]
pub struct LoginAttempt {
    /// How long to wait before checking the password, whether it is right or not, and whether
    /// the email address is known or not. If too many logins wait already, check at once; a
    /// login is never refused because of its email address alone.
    pub delay: Duration,
    client: ClientNetwork,
    keys: LoginKeys,
    moment: Moment,
    pair: Place,
    network: Place,
    /// `None` if there was no room.
    email: Option<Place>,
}

#[derive(Debug, Clone, Copy)]
struct LoginKeys {
    pair: Key,
    network: Key,
    email: Key,
}

/// Thread-safe. Each call takes one lock for both the check and the count, waits for nothing
/// else and cannot be cancelled halfway. Several limits are counted together or not at all.
pub struct RateLimiter {
    clock: Arc<dyn MonotonicClock>,
    /// Two fingerprints of 64 bits, with random keys that no client knows.
    hashers: [RandomState; 2],
    tables: Mutex<Tables>,
}

struct Tables {
    /// Never goes back, even if the clock does.
    now: Moment,
    /// Separate, because one person can have many networks of IPv6.
    v4: NetworkTables,
    v6: NetworkTables,
    emails: Table,
    users: Table,
    warned: Option<Moment>,
}

struct NetworkTables {
    requests: Table,
    pairs: Table,
    failures: Table,
    /// Of one user from one network.
    reset_emails: Table,
    wrong_reset_codes: Table,
}

impl NetworkTables {
    fn new(capacity: usize, resets: usize) -> Self {
        Self {
            requests: Table::new(AUTH_REQUESTS, capacity),
            pairs: Table::new(LOGIN_FAILURES_PER_EMAIL_AND_NETWORK, capacity),
            failures: Table::new(LOGIN_FAILURES_PER_NETWORK, capacity),
            reset_emails: Table::new(RESET_EMAILS_PER_NETWORK, resets),
            wrong_reset_codes: Table::new(WRONG_RESET_CODES_PER_NETWORK, resets),
        }
    }
}

impl Tables {
    fn all(&mut self) -> [&mut Table; 12] {
        let Self { v4, v6, .. } = self;
        [
            &mut v4.requests,
            &mut v4.pairs,
            &mut v4.failures,
            &mut v4.reset_emails,
            &mut v4.wrong_reset_codes,
            &mut v6.requests,
            &mut v6.pairs,
            &mut v6.failures,
            &mut v6.reset_emails,
            &mut v6.wrong_reset_codes,
            &mut self.emails,
            &mut self.users,
        ]
    }

    const fn of(&mut self, client: ClientNetwork) -> &mut NetworkTables {
        match client.0 {
            Network::V4(_) => &mut self.v4,
            Network::V6(_) => &mut self.v6,
        }
    }
}

impl RateLimiter {
    pub fn new(clock: Arc<dyn MonotonicClock>) -> Self {
        Self::with_capacity(
            clock,
            LIMITER_KEYS_PER_NETWORK_OR_EMAIL,
            LIMITER_KEYS_PER_USER,
            LIMITER_KEYS_PER_RESET,
        )
    }

    pub(crate) fn with_capacity(
        clock: Arc<dyn MonotonicClock>,
        others: usize,
        users: usize,
        resets: usize,
    ) -> Self {
        Self {
            clock,
            hashers: [RandomState::new(), RandomState::new()],
            tables: Mutex::new(Tables {
                now: 0,
                v4: NetworkTables::new(others, resets),
                v6: NetworkTables::new(others, resets),
                emails: Table::new(LOGIN_FAILURES_PER_EMAIL, others),
                users: Table::new(USER_REQUESTS, users),
                warned: None,
            }),
        }
    }

    /// Counts a request to an authentication endpoint.
    pub fn auth_request(&self, client: ClientNetwork) -> Result<(), TooMany> {
        let key = self.key(client);
        let mut tables = self.lock();
        let now = tables.now;
        request(&mut tables.of(client).requests, key, now)
    }

    /// Counts any other request of a user.
    pub fn user_request(&self, user: UserId) -> Result<(), TooMany> {
        let key = self.key(user);
        let mut tables = self.lock();
        let now = tables.now;
        request(&mut tables.users, key, now)
    }

    /// Asks for a login. The email address may be unknown: the limiter does not know either,
    /// so the answer reveals nothing.
    pub fn begin_login(
        &self,
        client: ClientNetwork,
        email: &EmailAddress,
    ) -> Result<LoginAttempt, TooMany> {
        let keys = LoginKeys {
            pair: self.key((client, email.canonical())),
            network: self.key(client),
            email: self.key(email.canonical()),
        };
        let mut tables = self.lock();
        let now = tables.now;
        let own = tables.of(client);
        let waits = [
            own.pairs.wait(&keys.pair, now),
            own.failures.wait(&keys.network, now),
        ];
        // `None` is the smallest.
        if let Some(wait) = waits.into_iter().max().flatten() {
            return Err(too_many(wait));
        }
        let pair = own.pairs.record(keys.pair, now);
        let network = own.failures.record(keys.network, now);
        let failures = tables.emails.count(&keys.email, now);
        let email = tables.emails.record_latest(keys.email, now);
        Ok(LoginAttempt {
            delay: delay(failures),
            client,
            keys,
            moment: now,
            pair,
            network,
            email,
        })
    }

    /// The login was successful, or the password was never compared. Does not touch earlier
    /// failures.
    pub fn forgive(&self, attempt: LoginAttempt) {
        let LoginAttempt { keys, moment, .. } = attempt;
        let mut tables = self.lock();
        let own = tables.of(attempt.client);
        own.pairs.forget(&keys.pair, attempt.pair, moment);
        own.failures.forget(&keys.network, attempt.network, moment);
        if let Some(place) = attempt.email {
            tables.emails.forget(&keys.email, place, moment);
        }
    }

    fn key(&self, value: impl Hash) -> Key {
        [&self.hashers[0], &self.hashers[1]].map(|hasher| hasher.hash_one(&value))
    }

    /// Takes the lock, moves on to the present and removes what no longer counts.
    fn lock(&self) -> MutexGuard<'_, Tables> {
        // Nothing in here can panic halfway through a change.
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        let elapsed = self.clock.elapsed().as_nanos();
        let now = Moment::try_from(elapsed).unwrap_or(Moment::MAX);
        let now = now.max(tables.now);
        tables.now = now;
        let mut is_full = false;
        for table in tables.all() {
            table.expire(now);
            is_full |= table.is_full();
        }
        // At most once a minute, because an attacker decides how often this happens.
        let quiet = nanoseconds(time::Duration::MINUTE);
        if is_full && tables.warned.is_none_or(|last| now - last >= quiet) {
            tables.warned = Some(now);
            warn!(
                "the rate limiter is full; new clients share a small allowance, or have only their own \
                 limits for a reset"
            );
        }
        tables
    }
}

fn request(table: &mut Table, key: Key, now: Moment) -> Result<(), TooMany> {
    if let Some(wait) = table.wait(&key, now) {
        return Err(too_many(wait));
    }
    table.record(key, now);
    Ok(())
}

const fn too_many(wait: Moment) -> TooMany {
    TooMany {
        retry_after: Duration::from_nanos(wait),
    }
}

/// `failures` of this email address so far, or `None` if there was no room to count them. Then
/// the longest delay applies, because it might be under attack.
fn delay(failures: Option<usize>) -> Duration {
    let failures = failures.unwrap_or(usize::MAX);
    let delay = LOGIN_DELAYS.iter().find(|(count, _)| failures >= *count);
    delay.map_or(Duration::ZERO, |(_, delay)| delay.unsigned_abs())
}

#[cfg(test)]
mod tests;
