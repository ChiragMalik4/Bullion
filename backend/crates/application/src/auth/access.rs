use std::sync::Arc;

use domain::{SessionId, UserId};

use crate::ports::{AccessTokenError, AccessTokens};
use crate::{ClientNetwork, RateLimiter, TooMany};

/// Decides whether a request may go on: by its access token, and by how many there were.
#[derive(Clone)]
pub struct AuthenticationService {
    tokens: Arc<dyn AccessTokens>,
    limiter: Arc<RateLimiter>,
}

/// Who sent a request, proven by an access token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller {
    pub user_id: UserId,
    pub session_id: SessionId,
}

/// Why a request with an access token may not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unauthenticated {
    /// The app should get a new token.
    Expired,
    /// Never says what is wrong with the token.
    Invalid,
    TooMany(TooMany),
}

impl AuthenticationService {
    pub fn new(tokens: Arc<dyn AccessTokens>, limiter: Arc<RateLimiter>) -> Self {
        Self { tokens, limiter }
    }

    /// Counts a request to an authentication endpoint, which needs no token.
    pub fn admit(&self, client: ClientNetwork) -> Result<(), TooMany> {
        self.limiter.auth_request(client)
    }

    /// Checks the token, then counts the request of its user. The session is not looked up: a
    /// token works until it expires (ADR-0006).
    pub fn authenticate(&self, token: &str) -> Result<Caller, Unauthenticated> {
        let claims = self.tokens.verify(token).map_err(|error| match error {
            AccessTokenError::Expired => Unauthenticated::Expired,
            AccessTokenError::Invalid => Unauthenticated::Invalid,
        })?;
        let counted = self.limiter.user_request(claims.user_id);
        counted.map_err(Unauthenticated::TooMany)?;
        Ok(Caller {
            user_id: claims.user_id,
            session_id: claims.session_id,
        })
    }
}
