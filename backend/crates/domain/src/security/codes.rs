use time::OffsetDateTime;

use super::policy::{CODE_LIFETIME, EMAILS, Limit, WRONG_CODES};
use super::secret::hidden;
use crate::{DomainError, UserId};

/// How many codes there are: 000000 to 999999.
const CODES: u32 = 1_000_000;

/// The six digits sent by email.
#[derive(Clone)]
pub struct EmailCode(String);

impl EmailCode {
    /// Makes a code from 32 random bits, or `None` if they must be drawn again: the last
    /// incomplete million would make some codes more likely than others.
    pub fn from_random(bits: u32) -> Option<Self> {
        let usable = u32::MAX - (u32::MAX % CODES);
        (bits < usable).then(|| Self(format!("{:06}", bits % CODES)))
    }

    /// Text, because leading zeros count.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        if text.len() != 6 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(DomainError::InvalidText { kind: "EmailCode" });
        }
        Ok(Self(text.to_owned()))
    }

    /// Only for the email and for the hash.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

hidden!(EmailCode);

/// What a code allows. A code for one purpose never works for another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodePurpose {
    VerifyEmail,
    ResetPassword,
}

/// Whose code it is, and what for. Part of the hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CodeSubject {
    pub user_id: UserId,
    pub purpose: CodePurpose,
}

/// The keyed hash of a code, the only form that is stored.
///
/// There is no `==`: only the `CodeHasher` port compares hashes, in constant time.
///
/// ```compile_fail,E0369
/// # use domain::CodeHash;
/// let _ = CodeHash::from_bytes([0; 32]) == CodeHash::from_bytes([0; 32]);
/// ```
#[derive(Clone, Copy)]
pub struct CodeHash([u8; 32]);

impl CodeHash {
    pub const fn from_bytes(hash: [u8; 32]) -> Self {
        Self(hash)
    }

    /// Only for the storage and for the comparison in the adapter.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

hidden!(CodeHash);

#[derive(Debug, Clone, Copy)]
pub struct ActiveCode {
    pub hash: CodeHash,
    pub issued_at: OffsetDateTime,
}

/// The codes of one user for one purpose.
///
/// The wrong attempts belong to the user and the purpose, not to a code, so a replacement
/// does not reset them. Whoever stores this must change it under a lock.
#[derive(Debug, Clone, Default)]
pub struct CodeHistory {
    active: Option<ActiveCode>,
    wrong: Vec<OffsetDateTime>,
}

impl CodeHistory {
    pub const fn from_stored(active: Option<ActiveCode>, wrong: Vec<OffsetDateTime>) -> Self {
        Self { active, wrong }
    }

    pub const fn active(&self) -> Option<&ActiveCode> {
        self.active.as_ref()
    }

    /// The times of the wrong attempts that still count.
    pub fn wrong_attempts(&self) -> &[OffsetDateTime] {
        &self.wrong
    }

    /// Makes a new code the only one that works.
    pub fn issue(&mut self, hash: CodeHash, now: OffsetDateTime) {
        self.active = Some(ActiveCode {
            hash,
            issued_at: now,
        });
    }

    /// The hash to compare a code with. `None` if no code can be right now; the caller then
    /// still asks the `CodeHasher`, which does the same work for nothing.
    pub fn candidate(&self, now: OffsetDateTime) -> Option<&CodeHash> {
        let active = self.active.as_ref()?;
        let is_live = now < active.issued_at + CODE_LIFETIME;
        let is_allowed = next_allowed_at(&WRONG_CODES, &self.wrong, now).is_none();
        (is_live && is_allowed).then_some(&active.hash)
    }

    /// Records an attempt. `matches` is the answer of the `CodeHasher` for the
    /// [`candidate`](Self::candidate) of the same moment. True means that the code was right
    /// and is now used up. False never says why.
    pub fn attempt(&mut self, matches: bool, now: OffsetDateTime) -> bool {
        // Without a candidate nothing can be guessed, so nothing is counted either.
        if self.candidate(now).is_none() {
            return false;
        }
        if matches {
            self.active = None;
            return true;
        }
        let longest = WRONG_CODES.map(|limit| limit.period).into_iter().max();
        let still_counts = |at: &OffsetDateTime| longest.is_some_and(|period| now < *at + period);
        self.wrong.retain(still_counts);
        self.wrong.push(now);
        false
    }
}

/// When the next email may go to an address that got emails at these times, or `None` if one
/// may be sent now.
pub fn next_email_allowed_at(
    sent: &[OffsetDateTime],
    now: OffsetDateTime,
) -> Option<OffsetDateTime> {
    next_allowed_at(&EMAILS, sent, now)
}

/// The earliest time at which every limit allows another event, or `None` for now. An event
/// counts from its own time until just before the end of the period. One from the future,
/// after a corrected clock, counts too.
fn next_allowed_at(
    limits: &[Limit],
    events: &[OffsetDateTime],
    now: OffsetDateTime,
) -> Option<OffsetDateTime> {
    let mut events = events.to_vec();
    events.sort_unstable();
    let ends = limits.iter().filter_map(|limit| {
        let blocking = events.len().checked_sub(limit.count)?;
        let end = *events.get(blocking)? + limit.period;
        (now < end).then_some(end)
    });
    ends.max()
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::*;

    const START: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
    const MICRO: Duration = Duration::microseconds(1);

    fn hash(value: u8) -> CodeHash {
        CodeHash::from_bytes([value; 32])
    }

    fn with_code(now: OffsetDateTime) -> CodeHistory {
        let mut history = CodeHistory::default();
        history.issue(hash(1), now);
        history
    }

    #[test]
    fn every_code_is_equally_likely() {
        assert_eq!(EmailCode::from_random(0).unwrap().reveal(), "000000");
        assert_eq!(
            EmailCode::from_random(1_000_042).unwrap().reveal(),
            "000042"
        );
        let last = EmailCode::from_random(4_293_999_999).unwrap();
        assert_eq!(last.reveal(), "999999");
        // 4,294 complete millions are used and nothing after them.
        assert_eq!((u64::from(u32::MAX) + 1) / 1_000_000, 4_294);
        for beyond in [4_294_000_000, u32::MAX] {
            assert!(EmailCode::from_random(beyond).is_none());
        }
    }

    #[test]
    fn a_code_is_six_digits_with_their_leading_zeros() {
        assert_eq!(EmailCode::parse("000123").unwrap().reveal(), "000123");
        for wrong in [
            "", "123", "12345", "1234567", "12345a", " 12345", "+12345", "१२",
        ] {
            assert!(EmailCode::parse(wrong).is_err(), "{wrong}");
        }
        let shown = format!("{:?}{:?}", EmailCode::parse("773311").unwrap(), hash(77));
        assert_eq!(shown, "EmailCode(hidden)CodeHash(hidden)");
    }

    #[test]
    fn a_code_works_once_and_for_less_than_ten_minutes() {
        let mut history = with_code(START);
        let last = START + Duration::minutes(10) - MICRO;
        assert!(history.candidate(START + Duration::minutes(10)).is_none());
        assert!(!history.clone().attempt(true, START + Duration::minutes(10)));
        assert!(history.attempt(true, last));
        assert!(history.active().is_none());
        assert!(!history.attempt(true, last));
    }

    #[test]
    fn a_replacement_is_the_only_code() {
        let mut history = with_code(START);
        history.issue(hash(2), START + MICRO);
        let candidate = history.candidate(START + MICRO).unwrap();
        assert_eq!(candidate.as_bytes(), &[2; 32]);
    }

    #[test]
    fn a_replacement_does_not_reset_the_wrong_attempts() {
        let mut history = with_code(START);
        for _ in 0..4 {
            assert!(!history.attempt(false, START));
        }
        history.issue(hash(2), START);
        assert!(history.candidate(START).is_some());
        assert!(!history.attempt(false, START));
        // Now even the right code is refused, and so is that of another replacement.
        assert!(!history.attempt(true, START));
        let last = START + Duration::minutes(15) - MICRO;
        history.issue(hash(3), last);
        assert!(!history.attempt(true, last));
        // What is refused anyway does not count.
        assert_eq!(history.wrong_attempts().len(), 5);
        assert!(history.attempt(true, START + Duration::minutes(15)));
    }

    #[test]
    fn at_most_twenty_wrong_attempts_in_any_day() {
        let mut history = CodeHistory::default();
        let mut now = START;
        // Guesses as often as possible for three days, always with a fresh code.
        let mut guesses = Vec::new();
        while now < START + Duration::days(3) {
            history.issue(hash(1), now);
            while history.candidate(now).is_some() {
                history.attempt(false, now);
                guesses.push(now);
            }
            now += Duration::minutes(1);
        }
        assert_eq!(guesses.len(), 60);
        let day = Duration::hours(24);
        for first in &guesses {
            let within = guesses
                .iter()
                .filter(|at| *at >= first && **at < *first + day);
            assert!(within.count() <= 20);
        }
        assert!(history.wrong_attempts().len() <= 20);
    }

    #[test]
    fn an_attempt_without_an_active_code_does_not_count() {
        let mut history = CodeHistory::default();
        for _ in 0..100 {
            assert!(!history.attempt(true, START));
            assert!(!history.attempt(false, START));
        }
        assert!(history.wrong_attempts().is_empty());
    }

    #[test]
    fn a_clock_that_goes_back_allows_nothing_more() {
        let later = START + Duration::hours(1);
        let mut history = CodeHistory::from_stored(None, vec![later; 5]);
        history.issue(hash(1), START);
        assert!(history.candidate(START).is_none());
        assert!(next_email_allowed_at(&[later], START).is_some());
    }

    #[test]
    fn emails_to_one_address_are_limited() {
        let at = |seconds| START + Duration::seconds(seconds);
        let next = |sent: &[i64], now: i64| {
            let sent: Vec<_> = sent.iter().copied().map(at).collect();
            next_email_allowed_at(&sent, at(now)).map(|time| (time - START).whole_seconds())
        };
        assert_eq!(next(&[], 0), None);
        assert_eq!(next(&[0], 59), Some(60));
        assert_eq!(next(&[0], 60), None);
        assert_eq!(next(&[0, 100, 200], 300), Some(3_600));
        assert_eq!(next(&[200, 0, 100], 3_599), Some(3_600));
        assert_eq!(next(&[0, 100, 200], 3_600), None);
        let ten: Vec<_> = (0..10).map(|n| n * 4_000).collect();
        assert_eq!(next(&ten, 40_000), Some(86_400));
        assert_eq!(next(&ten, 86_400), None);
        assert_eq!(next(&ten[..9], 40_000), None);
    }
}
