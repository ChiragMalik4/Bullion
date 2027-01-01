//! Every approved number of the security policy (OQ-100, ADR-0010). Nothing else in the
//! code repeats one of them. A change needs the approval of the project owner.

use time::Duration;

/// At most `count` events in any period of this length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub count: usize,
    pub period: Duration,
}

const fn limit(count: usize, period: Duration) -> Limit {
    Limit { count, period }
}

/// Unicode code points after normalisation, not bytes.
pub const PASSWORD_MIN_CHARS: usize = 15;
pub const PASSWORD_MAX_CHARS: usize = 128;
/// Longer input is refused before any work is done with it.
pub const PASSWORD_MAX_RAW_BYTES: usize = 2_048;

/// What one password hash costs (Argon2id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashingCost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

pub const HASHING_COST: HashingCost = HashingCost {
    memory_kib: 19 * 1_024,
    passes: 2,
    lanes: 1,
};
pub const HASH_SALT_BYTES: usize = 16;
pub const HASH_OUTPUT_BYTES: usize = 32;
pub const HASHES_AT_ONCE: usize = 4;
pub const HASHES_WAITING: usize = 16;
pub const HASH_WAIT: Duration = Duration::seconds(2);

pub const EMAIL_MAX_BYTES: usize = 254;
pub const EMAIL_LOCAL_MAX_BYTES: usize = 64;

pub const ACCESS_TOKEN_LIFETIME: Duration = Duration::minutes(15);
/// How far in the future a token may have been issued, for a corrected clock.
pub const ACCESS_TOKEN_CLOCK_TOLERANCE: Duration = Duration::seconds(60);
pub const ACCESS_TOKEN_MAX_BYTES: usize = 1_024;
/// How long a session lasts without being used (ADR-0006).
pub const SESSION_LIFETIME: Duration = Duration::days(30);
/// How long an extra public key may still be accepted, counted from the start of the server.
pub const EXTRA_KEY_MAX_LIFETIME: Duration = Duration::hours(24);

pub const CODE_LIFETIME: Duration = Duration::minutes(10);
/// Wrong codes for one user and purpose, across all codes sent.
pub const WRONG_CODES: [Limit; 2] = [
    limit(5, Duration::minutes(15)),
    limit(20, Duration::hours(24)),
];
/// Emails with a code to one user. Not to one address: whoever deletes the account and registers
/// the address again starts from zero (OQ-112).
pub const EMAILS: [Limit; 3] = [
    limit(1, Duration::seconds(60)),
    limit(3, Duration::hours(1)),
    limit(10, Duration::hours(24)),
];

/// Emails for a reset of one user that one network can cause, and wrong codes that it can enter:
/// half of what the user has in a day, so that one network cannot use up all of it (M6-1).
pub const RESET_EMAILS_PER_NETWORK: Limit = limit(5, Duration::hours(24));
pub const WRONG_RESET_CODES_PER_NETWORK: Limit = limit(10, Duration::hours(24));

/// Tasks in the background, whether they wait, run or have only been announced.
pub const BACKGROUND_PLACES: usize = 100;
/// How many of them work at the same time. A commit does not wait for this.
pub const BACKGROUND_AT_ONCE: usize = 4;
/// How long sending one email may take.
pub const EMAIL_SENDING_LIMIT: Duration = Duration::seconds(10);

/// Requests to the authentication endpoints from one network.
pub const AUTH_REQUESTS: Limit = limit(10, Duration::minutes(1));
/// All other requests of one user.
pub const USER_REQUESTS: Limit = limit(300, Duration::minutes(1));
/// Failed logins with one email address from one network.
pub const LOGIN_FAILURES_PER_EMAIL_AND_NETWORK: Limit = limit(5, Duration::minutes(15));
/// Failed logins from one network, whatever the email address.
pub const LOGIN_FAILURES_PER_NETWORK: Limit = limit(30, Duration::minutes(15));
/// Failed logins with one email address from anywhere delay the answer, longest first.
/// They never refuse a login: anyone could then lock out a user (ADR-0010).
pub const LOGIN_DELAY_PERIOD: Duration = Duration::minutes(15);
pub const LOGIN_DELAYS: [(usize, Duration); 3] = [
    (40, Duration::seconds(4)),
    (20, Duration::seconds(2)),
    (10, Duration::seconds(1)),
];
/// Logins that wait for their delay at the same time. Any other skips the delay, and nothing
/// else: it still counts for every limit, and its password waits its turn to be hashed.
pub const LOGINS_WAITING: usize = 100;

/// How long old records stay before the periodic clean-up removes them. PostgreSQL decides with
/// its own clock and repeats these periods in migration 0007; a test compares both.
pub const USED_TOKENS_KEPT: Duration = Duration::days(30);
/// After they expired.
pub const EXPIRED_SESSIONS_KEPT: Duration = Duration::days(7);
pub const EXPIRED_CODES_KEPT: Duration = Duration::days(7);
pub const WRONG_CODES_KEPT: Duration = Duration::days(7);
/// The most records that one transaction of the clean-up removes.
pub const CLEAN_UP_BATCH: usize = 500;
/// The most batches of each kind in one run. The next run goes on with the rest.
pub const CLEAN_UP_BATCHES: usize = 100;
/// After the start of the server.
pub const CLEAN_UP_FIRST_RUN: Duration = Duration::minutes(1);
/// Between the end of a run and the next one.
pub const CLEAN_UP_PAUSE: Duration = Duration::hours(1);

/// The most keys that one table of the rate limiter remembers.
pub const LIMITER_KEYS_PER_NETWORK_OR_EMAIL: usize = 50_000;
pub const LIMITER_KEYS_PER_USER: usize = 10_000;
/// Pairs of a user and a network, in each table for resets.
pub const LIMITER_KEYS_PER_RESET: usize = 20_000;
/// While a table is full, all new keys together get this many times the limit of one.
pub const LIMITER_SHARED_FACTOR: usize = 10;
/// The memory of the whole rate limiter, with every table full.
pub const LIMITER_MAX_BYTES: usize = 256 * 1_024 * 1_024;

#[cfg(test)]
mod tests {
    use super::*;

    /// Repeats the approved numbers, so that a change is a deliberate one in two places.
    #[test]
    fn the_numbers_are_the_approved_ones() {
        assert_eq!((PASSWORD_MIN_CHARS, PASSWORD_MAX_CHARS), (15, 128));
        assert_eq!(HASHING_COST.memory_kib, 19_456);
        assert_eq!((HASHING_COST.passes, HASHING_COST.lanes), (2, 1));
        assert_eq!((HASH_SALT_BYTES, HASH_OUTPUT_BYTES), (16, 32));
        assert_eq!((HASHES_AT_ONCE, HASHES_WAITING), (4, 16));
        assert_eq!(HASH_WAIT.whole_seconds(), 2);
        assert_eq!((EMAIL_MAX_BYTES, EMAIL_LOCAL_MAX_BYTES), (254, 64));
        assert_eq!(ACCESS_TOKEN_LIFETIME.whole_seconds(), 900);
        assert_eq!(ACCESS_TOKEN_CLOCK_TOLERANCE.whole_seconds(), 60);
        assert_eq!(ACCESS_TOKEN_MAX_BYTES, 1_024);
        assert_eq!(SESSION_LIFETIME.whole_days(), 30);
        assert_eq!(EXTRA_KEY_MAX_LIFETIME.whole_hours(), 24);
        assert_eq!(CODE_LIFETIME.whole_seconds(), 600);
        let seconds = |limit: Limit| (limit.count, limit.period.whole_seconds());
        assert_eq!(WRONG_CODES.map(seconds), [(5, 900), (20, 86_400)]);
        assert_eq!(EMAILS.map(seconds), [(1, 60), (3, 3_600), (10, 86_400)]);
        assert_eq!(seconds(RESET_EMAILS_PER_NETWORK), (5, 86_400));
        assert_eq!(seconds(WRONG_RESET_CODES_PER_NETWORK), (10, 86_400));
        assert_eq!((BACKGROUND_PLACES, BACKGROUND_AT_ONCE), (100, 4));
        assert_eq!(EMAIL_SENDING_LIMIT.whole_seconds(), 10);
        assert_eq!(seconds(AUTH_REQUESTS), (10, 60));
        assert_eq!(seconds(USER_REQUESTS), (300, 60));
        assert_eq!(seconds(LOGIN_FAILURES_PER_EMAIL_AND_NETWORK), (5, 900));
        assert_eq!(seconds(LOGIN_FAILURES_PER_NETWORK), (30, 900));
        assert_eq!(LOGIN_DELAY_PERIOD.whole_seconds(), 900);
        let delays = LOGIN_DELAYS.map(|(count, delay)| (count, delay.whole_seconds()));
        assert_eq!(delays, [(40, 4), (20, 2), (10, 1)]);
        assert_eq!(LOGINS_WAITING, 100);
        assert_eq!(USED_TOKENS_KEPT.whole_days(), 30);
        assert_eq!(EXPIRED_SESSIONS_KEPT.whole_days(), 7);
        assert_eq!(EXPIRED_CODES_KEPT.whole_days(), 7);
        assert_eq!(WRONG_CODES_KEPT.whole_days(), 7);
        assert_eq!((CLEAN_UP_BATCH, CLEAN_UP_BATCHES), (500, 100));
        assert_eq!(CLEAN_UP_FIRST_RUN.whole_seconds(), 60);
        assert_eq!(CLEAN_UP_PAUSE.whole_seconds(), 3_600);
        assert_eq!(LIMITER_KEYS_PER_NETWORK_OR_EMAIL, 50_000);
        assert_eq!(LIMITER_KEYS_PER_USER, 10_000);
        assert_eq!(LIMITER_KEYS_PER_RESET, 20_000);
        assert_eq!(LIMITER_SHARED_FACTOR, 10);
        assert_eq!(LIMITER_MAX_BYTES, 268_435_456);
    }
}
