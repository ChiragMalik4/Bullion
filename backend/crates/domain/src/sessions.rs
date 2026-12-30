//! The sessions of a user: when a refresh token is accepted, and how sessions are named and
//! listed (ADR-0006).

use std::fmt;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::identity::short_text;
use crate::policy::SESSION_LIFETIME;
use crate::{DomainError, SessionId};

/// How the user or the app calls a device. A description for the list of the user's own
/// sessions and nothing else: it proves nothing about the device, and no decision may use it.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceLabel(String);

impl DeviceLabel {
    /// The same rules as for a [`UserName`](crate::UserName).
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        short_text("DeviceLabel", text).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Personal data, so not in logs.
impl fmt::Debug for DeviceLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceLabel(hidden)")
    }
}

/// Why a session ended before it expired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionEndReason {
    /// The device signed out.
    Logout,
    /// The user ended it from one of their sessions.
    UserRevoked,
    /// A refresh token arrived that had been used before.
    TokenReuse,
    /// The user replaced a forgotten password. This ends all their sessions.
    PasswordReset,
}

/// A refresh token that was found, and its session, as they are while both are locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshState {
    pub is_token_used: bool,
    pub has_session_ended: bool,
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// What happens to a session when a refresh token arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshDecision {
    /// Nothing is written.
    Refuse,
    /// Somebody has a copy of the token. Nobody can tell who of the two is the thief, so the
    /// session ends for both. This must be stored although the request fails.
    EndForReuse,
    /// The token is exchanged, and the session lasts longer.
    Rotate {
        last_used_at: OffsetDateTime,
        expires_at: OffsetDateTime,
    },
}

impl RefreshState {
    /// `now` must be read after the session was locked. If the system clock was set back, the
    /// times of the session stay where they are.
    pub fn decide(&self, now: OffsetDateTime) -> RefreshDecision {
        if self.has_session_ended || now >= self.expires_at {
            RefreshDecision::Refuse
        } else if self.is_token_used {
            RefreshDecision::EndForReuse
        } else {
            RefreshDecision::Rotate {
                last_used_at: now.max(self.last_used_at),
                expires_at: (now + SESSION_LIFETIME).max(self.expires_at),
            }
        }
    }
}

/// Where a session is in the list of its user, which starts with the newest login. Neither
/// part ever changes, so a session never moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionPosition {
    pub created_at: OffsetDateTime,
    pub id: SessionId,
}

impl SessionPosition {
    pub const BYTES: usize = 24;

    /// The time in microseconds since 1970, then the ID.
    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let micros = self.created_at.unix_timestamp_nanos() / 1_000;
        let micros = i64::try_from(micros).unwrap_or(i64::MAX);
        let mut bytes = [0; Self::BYTES];
        let (time, id) = bytes.split_at_mut(8);
        time.copy_from_slice(&micros.to_be_bytes());
        id.copy_from_slice(self.id.as_uuid().as_bytes());
        bytes
    }

    /// `None` for anything that [`to_bytes`](Self::to_bytes) does not make: another length,
    /// or a time before 1970 or after the year 9999, which the database could not compare.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (time, id) = bytes.split_first_chunk()?;
        let micros = i64::from_be_bytes(*time);
        if micros < 0 {
            return None;
        }
        let created_at = OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1_000);
        Some(Self {
            created_at: created_at.ok()?,
            id: SessionId::from_uuid(Uuid::from_slice(id).ok()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::*;

    fn at(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::days(20_000) + Duration::seconds(seconds)
    }

    /// Used last at 0 and valid for 30 days.
    fn live() -> RefreshState {
        RefreshState {
            is_token_used: false,
            has_session_ended: false,
            last_used_at: at(0),
            expires_at: at(0) + SESSION_LIFETIME,
        }
    }

    #[test]
    fn a_live_token_of_a_live_session_is_exchanged() {
        let expected = RefreshDecision::Rotate {
            last_used_at: at(60),
            expires_at: at(60) + SESSION_LIFETIME,
        };
        assert_eq!(live().decide(at(60)), expected);
    }

    #[test]
    fn a_used_token_ends_a_live_session_only() {
        let used = RefreshState {
            is_token_used: true,
            ..live()
        };
        assert_eq!(used.decide(at(60)), RefreshDecision::EndForReuse);
        for (state, now) in [
            (used, used.expires_at),
            (
                RefreshState {
                    has_session_ended: true,
                    ..used
                },
                at(60),
            ),
        ] {
            assert_eq!(state.decide(now), RefreshDecision::Refuse);
        }
    }

    #[test]
    fn an_ended_session_is_refused() {
        let ended = RefreshState {
            has_session_ended: true,
            ..live()
        };
        assert_eq!(ended.decide(at(60)), RefreshDecision::Refuse);
    }

    #[test]
    fn a_session_expires_at_the_exact_moment() {
        let end = live().expires_at;
        let before = live().decide(end - Duration::microseconds(1));
        assert!(matches!(before, RefreshDecision::Rotate { .. }));
        for now in [end, end + Duration::microseconds(1)] {
            assert_eq!(live().decide(now), RefreshDecision::Refuse);
        }
    }

    #[test]
    fn a_clock_that_goes_back_changes_no_time() {
        let expected = RefreshDecision::Rotate {
            last_used_at: at(0),
            expires_at: at(0) + SESSION_LIFETIME,
        };
        assert_eq!(live().decide(at(-3_600)), expected);
    }

    #[test]
    fn a_label_follows_the_rules_of_a_name() {
        for label in ["Pixel 9", "आशा का फ़ोन", &"é".repeat(50)] {
            assert_eq!(DeviceLabel::parse(label).unwrap().as_str(), label);
        }
        for label in ["", " Pixel", "Pi\nxel", "\u{202e}lexiP", &"a".repeat(51)] {
            assert!(DeviceLabel::parse(label).is_err(), "{label:?}");
        }
        let label = DeviceLabel::parse("Pixel 9").unwrap();
        assert_eq!(format!("{label:?}"), "DeviceLabel(hidden)");
    }

    fn position(micros: i64, id: u128) -> SessionPosition {
        SessionPosition {
            created_at: at(0) + Duration::microseconds(micros),
            id: SessionId::from_uuid(Uuid::from_u128(id)),
        }
    }

    #[test]
    fn a_position_survives_as_bytes() {
        for position in [position(0, 1), position(999_999, u128::MAX)] {
            let bytes = position.to_bytes();
            assert_eq!(SessionPosition::from_bytes(&bytes), Some(position));
        }
    }

    #[test]
    fn bytes_that_are_no_position_are_refused() {
        let bytes = position(0, 1).to_bytes();
        let longer = [&bytes[..], &[0]].concat();
        for wrong in [&[][..], &bytes[..23], &longer] {
            assert_eq!(SessionPosition::from_bytes(wrong), None);
        }
        // Before 1970, and after the year 9999.
        for first in [0xff, 0x7f] {
            let mut wrong = bytes;
            wrong[0] = first;
            assert_eq!(SessionPosition::from_bytes(&wrong), None);
        }
    }

    #[test]
    fn the_time_decides_before_the_id() {
        assert!(position(1, 1) > position(0, 2));
        assert!(position(0, 2) > position(0, 1));
    }
}
