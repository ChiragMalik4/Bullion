use std::sync::Arc;

use domain::policy::{ACCESS_TOKEN_LIFETIME, SESSION_LIFETIME};
use domain::{RefreshTokenId, SessionEndReason, SessionId, UserId};
use time::Duration;

use super::recorder::Recorder;
use super::{Fixture, NoSecrets};
use crate::ports::{
    AccessTokens as _, IdGenerator as _, NewSession, SecretGenerator as _, SessionStart,
    SessionStore as _,
};
use crate::test_support::contracts::StoredSession;
use crate::test_support::fakes::{CommitFault, RecordingPause, SequentialSecrets};
use crate::test_support::samples::at;
use crate::{Caller, SessionError, SessionPorts, SessionService, SessionTokens};

/// The service, with everything that it writes in one record.
struct Setup {
    base: Fixture,
    ports: Arc<Recorder>,
    sessions: SessionService,
}

impl Setup {
    fn new() -> Self {
        Self::with(Fixture::new())
    }

    fn with(base: Fixture) -> Self {
        let (store, passwords) = (base.store.clone(), base.passwords.clone());
        let ports = Arc::new(Recorder::new(store, passwords, RecordingPause::open()));
        let sessions = SessionService::new(SessionPorts {
            store: ports.clone(),
            reader: Arc::new(base.store.clone()),
            tokens: base.tokens.clone(),
            secrets: base.secrets.clone(),
            ids: base.ids.clone(),
            clock: base.clock.clone(),
        });
        Self {
            base,
            ports,
            sessions,
        }
    }

    /// Registers a user, who gets a first session at the present time.
    async fn user(&self, email: &str) -> (Caller, SessionTokens) {
        let tokens = self.base.register(email).await.unwrap().tokens;
        (self.caller(&tokens), tokens)
    }

    /// Who sends requests with this access token.
    fn caller(&self, tokens: &SessionTokens) -> Caller {
        let claims = self.base.tokens.verify(tokens.access_token.reveal());
        let claims = claims.unwrap();
        Caller {
            user_id: claims.user_id,
            session_id: claims.session_id,
        }
    }

    /// Another session of a user, which starts at this second.
    async fn another(&self, user_id: UserId, second: i64) -> Caller {
        let token = self.base.secrets.refresh_token().unwrap();
        let session = NewSession {
            id: SessionId::from_uuid(self.base.ids.new_id()),
            device_label: None,
            created_at: at(second),
            expires_at: at(second) + SESSION_LIFETIME,
            refresh_token_id: RefreshTokenId::from_uuid(self.base.ids.new_id()),
            refresh_token_hash: self.base.secrets.refresh_token_hash(&token),
        };
        let hash = self.base.store.password_hash(user_id).unwrap();
        let started = self.base.store.start(user_id, &hash, &session).await;
        assert_eq!(started, Ok(SessionStart::Started));
        Caller {
            user_id,
            session_id: session.id,
        }
    }

    async fn refresh(&self, tokens: &SessionTokens) -> Result<SessionTokens, SessionError> {
        let token = tokens.refresh_token.reveal();
        self.sessions.refresh(token, "req_test").await
    }

    fn stored(&self, id: SessionId) -> StoredSession {
        self.base.store.session(id).unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_refresh_gives_new_tokens_and_a_longer_session() {
    let s = Setup::new();
    let (caller, first) = s.user("asha@example.com").await;
    s.base.clock.set(at(600));
    let second = s.refresh(&first).await.unwrap();
    assert_eq!(second.access_expires_at, at(600) + ACCESS_TOKEN_LIFETIME);
    assert_eq!(second.refresh_expires_at, at(600) + SESSION_LIFETIME);
    assert_eq!(s.caller(&second), caller);
    let id = |tokens: &SessionTokens| {
        let claims = s.base.tokens.verify(tokens.access_token.reveal());
        claims.unwrap().token_id
    };
    assert_ne!(id(&first), id(&second));

    let stored = s.stored(caller.session_id);
    assert_eq!((stored.created_at, stored.last_used_at), (at(0), at(600)));
    assert_eq!(stored.expires_at, second.refresh_expires_at);
    let secrets = SequentialSecrets::default();
    let expected = [
        (&first.refresh_token, at(0), Some(at(600))),
        (&second.refresh_token, at(600), None),
    ];
    let expected = expected.map(|(t, issued, used)| (secrets.refresh_token_hash(t), issued, used));
    let tokens = stored.tokens.iter();
    let found: Vec<_> = tokens.map(|t| (t.hash, t.issued_at, t.used_at)).collect();
    assert_eq!(found, expected);
    assert!(stored.records.is_empty());

    // The next one goes on from there.
    s.refresh(&second).await.unwrap();
    assert_eq!(s.ports.take(), ["lock", "lock"]);
}

#[tokio::test(start_paused = true)]
async fn a_used_token_ends_only_its_session_and_is_recorded_once() {
    let s = Setup::new();
    let (caller, first) = s.user("asha@example.com").await;
    let other = s.another(caller.user_id, 0).await;
    let second = s.refresh(&first).await.unwrap();
    s.base.clock.set(at(60));
    for tokens in [&first, &first, &second, &first] {
        let error = s.refresh(tokens).await.unwrap_err();
        assert_eq!(error, SessionError::Unauthenticated);
    }
    let stored = s.stored(caller.session_id);
    assert_eq!(stored.end, Some((SessionEndReason::TokenReuse, at(60))));
    let [(action, record)] = &stored.records[..] else {
        panic!("not exactly one audit entry");
    };
    assert_eq!(action, "REFRESH_TOKEN_REUSE_DETECTED");
    assert_eq!(record.request_id, "req_test");
    assert!(s.stored(other.session_id).end.is_none());
}

#[tokio::test(start_paused = true)]
async fn two_refreshes_at_once_end_the_session() {
    let s = Setup::new();
    let (caller, tokens) = s.user("asha@example.com").await;
    let (a, b) = tokio::join!(s.refresh(&tokens), s.refresh(&tokens));
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    let winner = a.or(b).unwrap();
    let error = s.refresh(&winner).await.unwrap_err();
    assert_eq!(error, SessionError::Unauthenticated);
    assert!(s.stored(caller.session_id).end.is_some());
}

#[tokio::test(start_paused = true)]
async fn worthless_tokens_are_refused_in_the_same_way() {
    let s = Setup::new();
    let (caller, tokens) = s.user("asha@example.com").await;
    let refuse = async |token: &str| {
        let error = s.sessions.refresh(token, "req_test").await.unwrap_err();
        assert_eq!(error, SessionError::Unauthenticated, "{token}");
    };
    // Those of another form do not reach the database.
    for token in ["", "x", tokens.access_token.reveal()] {
        refuse(token).await;
    }
    assert_eq!(s.ports.take(), [""; 0]);
    refuse(&"x".repeat(43)).await;

    // Unused until the last moment.
    let before = s.stored(caller.session_id);
    s.base.clock.set(tokens.refresh_expires_at);
    refuse(tokens.refresh_token.reveal()).await;
    assert_eq!(s.stored(caller.session_id), before);
    let last = tokens.refresh_expires_at - Duration::microseconds(1);
    s.base.clock.set(last);
    let next = s.refresh(&tokens).await.unwrap();
    assert_eq!(next.refresh_expires_at, last + SESSION_LIFETIME);

    s.sessions.logout(caller, "req_test").await.unwrap();
    let ended = s.stored(caller.session_id);
    for token in [&next, &tokens] {
        refuse(token.refresh_token.reveal()).await;
    }
    assert_eq!(s.stored(caller.session_id), ended);
}

#[tokio::test(start_paused = true)]
async fn a_clock_that_goes_back_shortens_no_session() {
    let s = Setup::new();
    let (caller, first) = s.user("asha@example.com").await;
    s.base.clock.set(at(-3_600));
    let second = s.refresh(&first).await.unwrap();
    assert_eq!(second.refresh_expires_at, first.refresh_expires_at);
    let stored = s.stored(caller.session_id);
    assert_eq!(stored.last_used_at, at(0));
    assert_eq!(stored.expires_at, first.refresh_expires_at);
}

/// Both possible states, and that the server does nothing to find out which it is.
#[tokio::test(start_paused = true)]
async fn an_unknown_refresh_is_reported_and_followed_by_nothing() {
    for (fault, is_stored) in [
        (CommitFault::LostBeforeStoring, false),
        (CommitFault::LostAfterStoring, true),
    ] {
        let s = Setup::new();
        let (caller, tokens) = s.user("asha@example.com").await;
        let before = s.stored(caller.session_id);
        s.base.store.lose_next_commit(fault);
        let error = s.refresh(&tokens).await.unwrap_err();
        assert_eq!(error, SessionError::OutcomeUnknown);
        assert_eq!(s.ports.take(), ["lock"]);
        let after = s.stored(caller.session_id);
        assert!(after.end.is_none());
        assert_eq!(after != before, is_stored);
        assert_eq!(after.tokens.len(), 1 + usize::from(is_stored));

        // Why no client may send the token again: it works, or it ends the session.
        let again = s.refresh(&tokens).await;
        assert_eq!(again.is_err(), is_stored);
        assert_eq!(s.stored(caller.session_id).end.is_some(), is_stored);
    }
}

#[tokio::test(start_paused = true)]
async fn a_refresh_that_fails_changes_nothing() {
    let s = Setup::new();
    let (caller, tokens) = s.user("asha@example.com").await;
    let before = s.stored(caller.session_id);
    s.base.store.fail_next_begin();
    let error = s.refresh(&tokens).await.unwrap_err();
    assert_eq!(error, SessionError::Unavailable);
    // The lock, then the change.
    for failing in 0..2 {
        s.base.store.fail_operation_after(failing);
        let error = s.refresh(&tokens).await.unwrap_err();
        assert_eq!(error, SessionError::Unavailable, "{failing}");
    }
    assert_eq!(s.stored(caller.session_id), before);
    assert_eq!(s.ports.take(), ["lock"; 3]);
    // The token is as good as before.
    s.refresh(&tokens).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_reuse_that_cannot_be_stored_is_no_ordinary_refusal() {
    let s = Setup::new();
    let (caller, first) = s.user("asha@example.com").await;
    s.refresh(&first).await.unwrap();
    s.ports.take();
    s.base.store.fail_operation_after(1);
    let error = s.refresh(&first).await.unwrap_err();
    assert_eq!(error, SessionError::Unavailable);
    s.base
        .store
        .lose_next_commit(CommitFault::LostBeforeStoring);
    let error = s.refresh(&first).await.unwrap_err();
    assert_eq!(error, SessionError::OutcomeUnknown);
    assert_eq!(s.ports.take(), ["lock"; 2]);
    assert!(s.stored(caller.session_id).end.is_none());
    // Detected as soon as it arrives again.
    let error = s.refresh(&first).await.unwrap_err();
    assert_eq!(error, SessionError::Unauthenticated);
    assert!(s.stored(caller.session_id).end.is_some());
}

#[tokio::test(start_paused = true)]
async fn without_secrets_no_token_is_exchanged() {
    let mut base = Fixture::new();
    let tokens = base.register("asha@example.com").await.unwrap().tokens;
    base.secrets = Arc::new(NoSecrets);
    let s = Setup::with(base);
    let error = s.refresh(&tokens).await.unwrap_err();
    assert_eq!(error, SessionError::Failed);
    assert_eq!(s.ports.take(), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn signing_out_twice_is_no_error() {
    let s = Setup::new();
    let (caller, _) = s.user("asha@example.com").await;
    for _ in 0..2 {
        s.sessions.logout(caller, "req_test").await.unwrap();
    }
    let stored = s.stored(caller.session_id);
    assert_eq!(stored.end, Some((SessionEndReason::Logout, at(0))));
    assert_eq!(stored.records.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_user_ends_their_own_sessions_only() {
    let s = Setup::new();
    let (caller, _) = s.user("asha@example.com").await;
    let (stranger, _) = s.user("ravi@example.com").await;
    let other = s.another(caller.user_id, 0).await;
    let end = async |caller, target| s.sessions.end(caller, target, "req_test").await;
    for unknown in [
        stranger.session_id,
        SessionId::from_uuid(s.base.ids.new_id()),
    ] {
        let error = end(caller, unknown).await.unwrap_err();
        assert_eq!(error, SessionError::UnknownSession);
    }
    assert!(s.stored(stranger.session_id).end.is_none());
    for _ in 0..2 {
        end(caller, other.session_id).await.unwrap();
    }
    let stored = s.stored(other.session_id);
    assert_eq!(stored.end, Some((SessionEndReason::UserRevoked, at(0))));
    assert_eq!(stored.records.len(), 1);
    // An access token outlives its session, but can end nothing any more.
    let error = end(other, caller.session_id).await.unwrap_err();
    assert_eq!(error, SessionError::Unauthenticated);
    end(caller, caller.session_id).await.unwrap();
    assert!(s.stored(caller.session_id).end.is_some());
}

#[tokio::test(start_paused = true)]
async fn an_unknown_end_is_reported_and_not_repeated() {
    let s = Setup::new();
    let (caller, _) = s.user("asha@example.com").await;
    let other = s.another(caller.user_id, 0).await;
    let lost = CommitFault::LostBeforeStoring;
    s.base.store.lose_next_commit(lost);
    let ended = s.sessions.end(caller, other.session_id, "req_test").await;
    assert_eq!(ended, Err(SessionError::OutcomeUnknown));
    s.base.store.lose_next_commit(lost);
    let ended = s.sessions.logout(caller, "req_test").await;
    assert_eq!(ended, Err(SessionError::OutcomeUnknown));
    s.base.store.fail_next_begin();
    let ended = s.sessions.logout(caller, "req_test").await;
    assert_eq!(ended, Err(SessionError::Unavailable));
    assert_eq!(s.ports.take(), ["end"; 3]);
    assert!(s.base.store.sessions().iter().all(|s| s.end.is_none()));
}

/// Reads page after page, and returns the IDs and which of them were marked as current.
async fn traverse(s: &Setup, caller: Caller, limit: u16) -> (Vec<SessionId>, Vec<SessionId>) {
    let (mut ids, mut current, mut after) = (Vec::new(), Vec::new(), None);
    loop {
        let page = s.sessions.list(caller, after, limit).await.unwrap();
        assert!(page.sessions.len() <= limit.into());
        for session in &page.sessions {
            ids.push(session.id);
            if session.is_current {
                current.push(session.id);
            }
        }
        if page.next.is_none() {
            return (ids, current);
        }
        // Another page is promised only if there is something on it.
        assert_eq!(page.sessions.len(), usize::from(limit));
        after = page.next;
    }
}

#[tokio::test(start_paused = true)]
async fn every_page_size_shows_every_session_once() {
    let s = Setup::new();
    let (first, _) = s.user("asha@example.com").await;
    s.user("ravi@example.com").await;
    let mut expected = vec![first.session_id];
    // Three at a time, so that equal times are split between pages.
    for i in 1..=6 {
        let another = s.another(first.user_id, i / 3).await;
        expected.push(another.session_id);
    }
    expected.sort_by_key(|id| std::cmp::Reverse((s.stored(*id).created_at, *id)));
    for limit in 1..=8 {
        let (ids, current) = traverse(&s, first, limit).await;
        assert_eq!(ids, expected, "{limit}");
        assert_eq!(current, [first.session_id], "{limit}");
    }
    assert_eq!(expected[6], first.session_id, "it is not moved to the top");
}

#[tokio::test(start_paused = true)]
async fn the_list_needs_a_live_session_for_every_page() {
    let s = Setup::new();
    let (caller, _) = s.user("asha@example.com").await;
    let other = s.another(caller.user_id, 1).await;
    let page = s.sessions.list(caller, None, 1).await.unwrap();
    assert!(page.next.is_some());
    s.sessions
        .end(other, caller.session_id, "req_test")
        .await
        .unwrap();
    for after in [None, page.next] {
        let error = s.sessions.list(caller, after, 1).await.unwrap_err();
        assert_eq!(error, SessionError::Unauthenticated);
    }
    s.base.store.fail_operation_after(0);
    let error = s.sessions.list(other, None, 1).await.unwrap_err();
    assert_eq!(error, SessionError::Unavailable);
}
