use time::OffsetDateTime;

use super::policy::{ACCESS_TOKEN_CLOCK_TOLERANCE, ACCESS_TOKEN_LIFETIME};
use crate::{SessionId, TokenId, UserId};

/// What an access token says. The token is signed, not encrypted: these are IDs and times
/// only, and must stay so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessClaims {
    pub user_id: UserId,
    pub session_id: SessionId,
    pub token_id: TokenId,
    issued_at: i64,
}

impl AccessClaims {
    /// Tokens count in whole seconds, so the part of a second is dropped.
    pub const fn new(
        user_id: UserId,
        session_id: SessionId,
        token_id: TokenId,
        now: OffsetDateTime,
    ) -> Self {
        Self::from_timestamp(user_id, session_id, token_id, now.unix_timestamp())
    }

    /// `issued_at` in seconds since 1970, as in the token.
    pub const fn from_timestamp(
        user_id: UserId,
        session_id: SessionId,
        token_id: TokenId,
        issued_at: i64,
    ) -> Self {
        Self {
            user_id,
            session_id,
            token_id,
            issued_at,
        }
    }

    pub const fn issued_at(&self) -> i64 {
        self.issued_at
    }

    /// The first second in which the token is refused.
    pub const fn expires_at(&self) -> i64 {
        self.issued_at
            .saturating_add(ACCESS_TOKEN_LIFETIME.whole_seconds())
    }

    pub fn is_expired(&self, now: OffsetDateTime) -> bool {
        now.unix_timestamp() >= self.expires_at()
    }

    /// Whether the token claims to be from the future, beyond a corrected clock.
    pub fn is_premature(&self, now: OffsetDateTime) -> bool {
        let latest = now.unix_timestamp() + ACCESS_TOKEN_CLOCK_TOLERANCE.whole_seconds();
        self.issued_at > latest
    }
}

#[cfg(test)]
mod tests {
    use time::Duration;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_token_is_valid_for_exactly_fifteen_minutes() {
        let now = OffsetDateTime::UNIX_EPOCH + Duration::days(20_000);
        let id = Uuid::from_u128(1);
        let claims = AccessClaims::new(
            UserId::from_uuid(id),
            SessionId::from_uuid(id),
            TokenId::from_uuid(id),
            now + Duration::milliseconds(700),
        );
        assert_eq!(claims.expires_at() - claims.issued_at(), 900);
        assert!(!claims.is_expired(now));
        assert!(!claims.is_expired(now + Duration::milliseconds(899_999)));
        assert!(claims.is_expired(now + Duration::seconds(900)));
        assert!(!claims.is_premature(now - Duration::seconds(60)));
        assert!(claims.is_premature(now - Duration::seconds(61)));
    }
}
