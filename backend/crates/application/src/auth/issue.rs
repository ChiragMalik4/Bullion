//! What registration, login and refresh have in common: the secrets of a session.

use domain::policy::SESSION_LIFETIME;
use domain::{
    AccessClaims, AccessToken, DeviceLabel, RefreshToken, RefreshTokenId, SessionId, TokenId,
    UserId,
};
use time::OffsetDateTime;
use time::error::ComponentRange;

use crate::ports::{AccessTokens, IdGenerator, NewSession, SecretGenerator};

/// The secrets of a session, for its device only. They are shown once.
#[derive(Debug, Clone)]
pub struct SessionTokens {
    pub access_token: AccessToken,
    pub access_expires_at: OffsetDateTime,
    /// Good for one refresh.
    pub refresh_token: RefreshToken,
    /// When the session ends unless it is refreshed before.
    pub refresh_expires_at: OffsetDateTime,
}

/// Makes the secrets. Stores nothing.
#[derive(Clone, Copy)]
pub(super) struct Issuer<'a> {
    pub tokens: &'a dyn AccessTokens,
    pub secrets: &'a dyn SecretGenerator,
    pub ids: &'a dyn IdGenerator,
}

impl Issuer<'_> {
    /// A session that starts now, as it is stored and as its device gets it.
    pub fn start(
        self,
        user_id: UserId,
        device_label: Option<DeviceLabel>,
        refresh_token: RefreshToken,
        now: OffsetDateTime,
    ) -> Result<(NewSession, SessionTokens), ComponentRange> {
        let session = NewSession {
            id: SessionId::from_uuid(self.ids.new_id()),
            device_label,
            created_at: now,
            expires_at: now + SESSION_LIFETIME,
            refresh_token_id: RefreshTokenId::from_uuid(self.ids.new_id()),
            refresh_token_hash: self.secrets.refresh_token_hash(&refresh_token),
        };
        let tokens = self.sign(user_id, session.id, refresh_token, now, session.expires_at)?;
        Ok((session, tokens))
    }

    /// Signs an access token for a session and puts it next to its refresh token.
    pub fn sign(
        self,
        user_id: UserId,
        session_id: SessionId,
        refresh_token: RefreshToken,
        now: OffsetDateTime,
        refresh_expires_at: OffsetDateTime,
    ) -> Result<SessionTokens, ComponentRange> {
        let token_id = TokenId::from_uuid(self.ids.new_id());
        let claims = AccessClaims::new(user_id, session_id, token_id, now);
        Ok(SessionTokens {
            access_expires_at: OffsetDateTime::from_unix_timestamp(claims.expires_at())?,
            access_token: self.tokens.issue(&claims),
            refresh_token,
            refresh_expires_at,
        })
    }
}
