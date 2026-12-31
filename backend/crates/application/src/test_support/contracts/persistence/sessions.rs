//! Sessions after their start: exchanged tokens, ended sessions and the list of a user.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    DeviceLabel, PasswordHash, RefreshDecision, RefreshTokenHash, RefreshTokenId, SessionEndReason,
    SessionId, SessionPosition, UserId,
};
use time::OffsetDateTime;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

use super::users::UserHarness;
use crate::ports::{
    CommitError, CredentialReader, LiveSession, NewSession, NewUser, OwnCredentialReader,
    RefreshUnitOfWork, RepositoryError, Rotation, SessionEnding, SessionQuery, SessionReader,
    SessionRecord, SessionStart, SessionStore, SessionStoreError, SessionToEnd,
};
use crate::test_support::samples::{PREPARED_HASH, Samples, at};

/// Everything stored about one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub user_id: UserId,
    pub device_label: Option<DeviceLabel>,
    pub created_at: OffsetDateTime,
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub end: Option<(SessionEndReason, OffsetDateTime)>,
    /// In the order of their IDs, which is that of their creation.
    pub tokens: Vec<StoredToken>,
    /// The audit entries about this session, with their actions.
    pub records: Vec<(String, SessionRecord)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredToken {
    pub id: RefreshTokenId,
    pub hash: RefreshTokenHash,
    pub issued_at: OffsetDateTime,
    pub used_at: Option<OffsetDateTime>,
}

#[async_trait]
pub trait SessionHarness: UserHarness {
    fn sessions(&self) -> Arc<dyn SessionStore>;

    fn session_reader(&self) -> Arc<dyn SessionReader>;

    fn credentials(&self) -> Arc<dyn CredentialReader>;

    fn own_credentials(&self) -> Arc<dyn OwnCredentialReader>;

    /// The committed state. No port reads all of it.
    async fn stored_session(&self, id: SessionId) -> Option<StoredSession>;
}

/// The password hash of a user that the harness has prepared.
pub(super) fn prepared() -> PasswordHash {
    PasswordHash::from_stored(PREPARED_HASH.to_owned())
}

async fn start(h: &impl SessionHarness, user_id: UserId, session: &NewSession) {
    let started = h.sessions().start(user_id, &prepared(), session).await;
    assert_eq!(started, Ok(SessionStart::Started));
}

/// One user with this many sessions, which start at second 0 and expire at 60.
async fn user_with<const N: usize>(
    h: &impl SessionHarness,
    samples: &Samples,
) -> (UserId, [NewSession; N]) {
    let user_id = samples.id(UserId::from_uuid);
    h.prepare_user(user_id).await;
    let sessions = std::array::from_fn(|_| samples.session());
    for session in &sessions {
        start(h, user_id, session).await;
    }
    (user_id, sessions)
}

async fn lock(h: &impl SessionHarness, token: &RefreshTokenHash) -> Box<dyn RefreshUnitOfWork> {
    h.sessions().lock_by_token(token).await.unwrap().unwrap()
}

/// The exchange of a token at this second.
fn rotation(samples: &Samples, second: i64) -> Rotation {
    let next = samples.session();
    Rotation {
        token_id: next.refresh_token_id,
        token_hash: next.refresh_token_hash,
        issued_at: at(second),
        last_used_at: at(second),
        expires_at: at(second + 60),
    }
}

async fn rotate(h: &impl SessionHarness, token: &RefreshTokenHash, rotation: &Rotation) {
    let mut tx = lock(h, token).await;
    tx.rotate(rotation).await.unwrap();
    tx.commit().await.unwrap();
}

async fn stored(h: &impl SessionHarness, session: &NewSession) -> StoredSession {
    h.stored_session(session.id).await.unwrap()
}

fn untouched(user_id: UserId, session: &NewSession) -> StoredSession {
    StoredSession {
        user_id,
        device_label: session.device_label.clone(),
        created_at: session.created_at,
        last_used_at: session.created_at,
        expires_at: session.expires_at,
        end: None,
        tokens: vec![StoredToken {
            id: session.refresh_token_id,
            hash: session.refresh_token_hash,
            issued_at: session.created_at,
            used_at: None,
        }],
        records: Vec::new(),
    }
}

pub async fn a_login_stores_a_session_with_its_token(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [first]) = user_with(h, &samples).await;
    let without_label = NewSession {
        device_label: None,
        ..samples.session()
    };
    start(h, user_id, &without_label).await;
    for session in [&first, &without_label] {
        assert_eq!(stored(h, session).await, untouched(user_id, session));
    }

    let stranger = samples.session();
    let unknown = samples.id(UserId::from_uuid);
    let started = h.sessions().start(unknown, &prepared(), &stranger).await;
    assert_eq!(started, Ok(SessionStart::PasswordChanged));
    let same_token = NewSession {
        refresh_token_hash: first.refresh_token_hash,
        ..samples.session()
    };
    let started = h.sessions().start(user_id, &prepared(), &same_token).await;
    let duplicate = SessionStoreError::Repository(RepositoryError::Duplicate);
    assert_eq!(started, Err(duplicate));
    for refused in [stranger, same_token] {
        assert_eq!(h.stored_session(refused.id).await, None);
    }
}

pub async fn a_user_is_found_by_their_address_in_whatever_case(h: &impl SessionHarness) {
    let samples = Samples::default();
    let user = samples.new_user("Asha.Rao@Example.com");
    let session = samples.session();
    let mut tx = h.registration().begin().await.unwrap();
    let own = tx.new_user().insert_user(&user).await.unwrap();
    own.insert_session(&session).await.unwrap();
    tx.commit().await.unwrap();

    let find = async |email: &str| {
        let email = domain::EmailAddress::parse(email).unwrap();
        h.credentials().find_credentials(&email).await.unwrap()
    };
    for email in ["asha.rao@example.com", "ASHA.RAO@EXAMPLE.COM"] {
        let found = find(email).await.unwrap();
        assert_eq!(found.password_hash.reveal(), user.password_hash.reveal());
        let profile = h.users().find_profile(user.id).await.unwrap();
        assert_eq!(Some(found.user), profile);
    }
    assert!(find("asha@example.com").await.is_none());

    // The session of a registration is like any other.
    assert_eq!(stored(h, &session).await, untouched(user.id, &session));
    let tx = lock(h, &session.refresh_token_hash).await;
    assert_eq!((tx.user_id(), tx.session_id()), (user.id, session.id));
}

pub async fn a_user_is_found_by_their_own_id(h: &impl SessionHarness) {
    let samples = Samples::default();
    let find = async |id| h.own_credentials().find_own(id).await.unwrap();
    let users = [
        ("Asha.Rao@Example.com", "$argon2id$first"),
        ("ravi@example.com", "$argon2id$second"),
    ];
    let users = users.map(|(email, hash)| NewUser {
        password_hash: PasswordHash::from_stored(hash.to_owned()),
        ..samples.new_user(email)
    });
    for user in &users {
        assert!(find(user.id).await.is_none());
        let mut tx = h.registration().begin().await.unwrap();
        tx.new_user().insert_user(user).await.unwrap();
        tx.commit().await.unwrap();
    }
    for user in &users {
        let found = find(user.id).await.unwrap();
        assert_eq!(found.password_hash.reveal(), user.password_hash.reveal());
        let profile = h.users().find_profile(user.id).await.unwrap();
        assert_eq!(Some(found.user), profile);
    }
    assert!(find(samples.id(UserId::from_uuid)).await.is_none());
}

pub async fn a_refresh_exchanges_the_token(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session, other]) = user_with(h, &samples).await;
    let next = rotation(&samples, 10);
    let mut tx = lock(h, &session.refresh_token_hash).await;
    assert_eq!((tx.user_id(), tx.session_id()), (user_id, session.id));
    let state = tx.state();
    assert!(!state.is_token_used && !state.has_session_ended);
    assert_eq!((state.last_used_at, state.expires_at), (at(0), at(60)));
    tx.rotate(&next).await.unwrap();
    // Nobody sees it before the commit.
    assert_eq!(stored(h, &session).await, untouched(user_id, &session));
    tx.commit().await.unwrap();

    let mut expected = untouched(user_id, &session);
    expected.last_used_at = at(10);
    expected.expires_at = at(70);
    expected.tokens[0].used_at = Some(at(10));
    expected.tokens.push(StoredToken {
        id: next.token_id,
        hash: next.token_hash,
        issued_at: at(10),
        used_at: None,
    });
    assert_eq!(stored(h, &session).await, expected);
    assert_eq!(stored(h, &other).await, untouched(user_id, &other));
    for (token, is_used) in [
        (session.refresh_token_hash, true),
        (next.token_hash, false),
        (other.refresh_token_hash, false),
    ] {
        let tx = lock(h, &token).await;
        assert_eq!(tx.state().is_token_used, is_used);
        tx.rollback().await.unwrap();
    }
}

pub async fn an_unfinished_refresh_changes_nothing(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session]) = user_with(h, &samples).await;
    for (drop_it, for_reuse) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut tx = lock(h, &session.refresh_token_hash).await;
        if for_reuse {
            let record = samples.session_record(10);
            tx.end_for_reuse(&record).await.unwrap();
        } else {
            tx.rotate(&rotation(&samples, 10)).await.unwrap();
        }
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        assert_eq!(stored(h, &session).await, untouched(user_id, &session));
    }
    rotate(h, &session.refresh_token_hash, &rotation(&samples, 10)).await;
}

pub async fn a_token_is_exchanged_only_once(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (_, [session]) = user_with(h, &samples).await;
    let mut tx = lock(h, &session.refresh_token_hash).await;
    tx.rotate(&rotation(&samples, 10)).await.unwrap();
    let again = tx.rotate(&rotation(&samples, 10)).await;
    assert_eq!(again, Err(RepositoryError::NotWritable));
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));

    rotate(h, &session.refresh_token_hash, &rotation(&samples, 10)).await;
    let before = stored(h, &session).await;
    let mut tx = lock(h, &session.refresh_token_hash).await;
    let again = tx.rotate(&rotation(&samples, 20)).await;
    assert_eq!(again, Err(RepositoryError::NotWritable));
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert_eq!(stored(h, &session).await, before);
}

pub async fn a_reuse_ends_the_session_for_good(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session, other]) = user_with(h, &samples).await;
    let next = rotation(&samples, 10);
    rotate(h, &session.refresh_token_hash, &next).await;
    let mut expected = stored(h, &session).await;

    let record = samples.session_record(20);
    let mut tx = lock(h, &session.refresh_token_hash).await;
    tx.end_for_reuse(&record).await.unwrap();
    tx.commit().await.unwrap();
    expected.end = Some((SessionEndReason::TokenReuse, at(20)));
    let action = "REFRESH_TOKEN_REUSE_DETECTED".to_owned();
    expected.records.push((action, record));
    assert_eq!(stored(h, &session).await, expected);
    assert_eq!(stored(h, &other).await, untouched(user_id, &other));

    // Neither token of it can change anything any more.
    for token in [session.refresh_token_hash, next.token_hash] {
        let mut tx = lock(h, &token).await;
        assert!(tx.state().has_session_ended);
        let again = tx.end_for_reuse(&samples.session_record(30)).await;
        assert_eq!(again, Err(RepositoryError::NotWritable));
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        let mut tx = lock(h, &token).await;
        let rotated = tx.rotate(&rotation(&samples, 30)).await;
        assert_eq!(rotated, Err(RepositoryError::NotWritable));
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    }
    assert_eq!(stored(h, &session).await, expected);
}

pub async fn an_unknown_token_locks_nothing(h: &impl SessionHarness) {
    let samples = Samples::default();
    let _: (_, [_; 1]) = user_with(h, &samples).await;
    let unknown = samples.session().refresh_token_hash;
    let locked = h.sessions().lock_by_token(&unknown).await.unwrap();
    assert!(locked.is_none());
}

pub async fn signing_out_ends_one_session_once(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session, other]) = user_with(h, &samples).await;
    let (record, own) = (samples.session_record(10), SessionToEnd::Own(session.id));
    let sessions = h.sessions();
    let ended = sessions.end(user_id, own, &record).await;
    assert_eq!(ended, Ok(SessionEnding::Ended));
    let mut expected = untouched(user_id, &session);
    expected.end = Some((SessionEndReason::Logout, at(10)));
    expected
        .records
        .push(("SESSION_REVOKED".to_owned(), record));
    assert_eq!(stored(h, &session).await, expected);

    let later = samples.session_record(20);
    let again = sessions.end(user_id, own, &later).await;
    assert_eq!(again, Ok(SessionEnding::HadEnded));
    assert_eq!(stored(h, &session).await, expected);
    assert_eq!(stored(h, &other).await, untouched(user_id, &other));
    let unknown = SessionToEnd::Own(samples.id(SessionId::from_uuid));
    let ended = sessions.end(user_id, unknown, &later).await;
    assert_eq!(ended, Ok(SessionEnding::Unknown));
}

pub async fn a_live_session_ends_others_of_its_user(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [caller, target, last]) = user_with(h, &samples).await;
    let (stranger, [foreign]) = user_with(h, &samples).await;
    let end = async |caller: &NewSession, target: SessionId, second| {
        let chosen = SessionToEnd::Chosen {
            caller: caller.id,
            target,
        };
        let record = samples.session_record(second);
        h.sessions().end(user_id, chosen, &record).await.unwrap()
    };
    let unknown = samples.id(SessionId::from_uuid);
    assert_eq!(end(&caller, foreign.id, 10).await, SessionEnding::Unknown);
    assert_eq!(end(&caller, unknown, 10).await, SessionEnding::Unknown);
    // The session of somebody else gives no rights either.
    let borrowed = end(&foreign, target.id, 10).await;
    assert_eq!(borrowed, SessionEnding::CallerNotLive);
    // At the moment when it expires.
    let expired = end(&caller, target.id, 60).await;
    assert_eq!(expired, SessionEnding::CallerNotLive);
    for session in [&caller, &target, &last] {
        assert_eq!(stored(h, session).await, untouched(user_id, session));
    }
    assert_eq!(stored(h, &foreign).await, untouched(stranger, &foreign));

    assert_eq!(end(&caller, target.id, 10).await, SessionEnding::Ended);
    let ended = stored(h, &target).await;
    assert_eq!(ended.end, Some((SessionEndReason::UserRevoked, at(10))));
    assert_eq!(ended.records.len(), 1);
    assert_eq!(end(&caller, target.id, 20).await, SessionEnding::HadEnded);
    assert_eq!(stored(h, &target).await, ended);
    // The ended one can end nothing, and a session can end itself.
    let too_late = end(&target, last.id, 20).await;
    assert_eq!(too_late, SessionEnding::CallerNotLive);
    assert_eq!(end(&caller, caller.id, 20).await, SessionEnding::Ended);
    let too_late = end(&caller, last.id, 20).await;
    assert_eq!(too_late, SessionEnding::CallerNotLive);
    assert_eq!(stored(h, &last).await, untouched(user_id, &last));
}

fn query(user_id: UserId, caller: &NewSession, second: i64) -> SessionQuery {
    SessionQuery {
        user_id,
        caller: caller.id,
        now: at(second),
        after: None,
        limit: 100,
    }
}

fn position(session: &NewSession) -> SessionPosition {
    SessionPosition {
        created_at: session.created_at,
        id: session.id,
    }
}

pub async fn the_list_has_the_live_sessions_newest_first(h: &impl SessionHarness) {
    let samples = Samples::default();
    let user_id = samples.id(UserId::from_uuid);
    h.prepare_user(user_id).await;
    // Several from the same moment, and not stored in the order of the list.
    let mut sessions = Vec::new();
    for second in [3, 1, 2, 2, 2, 5] {
        let session = NewSession {
            created_at: at(second),
            expires_at: at(second + 60),
            ..samples.session()
        };
        start(h, user_id, &session).await;
        sessions.push(session);
    }
    let _: (_, [_; 1]) = user_with(h, &samples).await;
    let without_label = NewSession {
        device_label: None,
        created_at: at(4),
        expires_at: at(64),
        ..samples.session()
    };
    start(h, user_id, &without_label).await;
    sessions.push(without_label);
    sessions.sort_by_key(|session| std::cmp::Reverse(position(session)));
    let listed = async |query: SessionQuery| {
        let found = h.session_reader().live_sessions(&query).await.unwrap();
        found.map(|found| found.iter().map(|s| s.id).collect::<Vec<_>>())
    };
    let ids: Vec<_> = sessions.iter().map(|session| session.id).collect();
    let all = query(user_id, &sessions[0], 10);
    assert_eq!(listed(all).await, Some(ids.clone()));

    // Every page size, from every position.
    for limit in [1, 3, 7] {
        for (index, session) in sessions.iter().enumerate() {
            let page = SessionQuery {
                after: Some(position(session)),
                limit,
                ..all
            };
            let expected = ids.iter().skip(index + 1).take(limit.into()).copied();
            assert_eq!(listed(page).await, Some(expected.collect()));
        }
    }

    // A refresh moves nothing, and an ended or expired session is not there.
    let refreshed = &sessions[3];
    let next = Rotation {
        expires_at: at(200),
        ..rotation(&samples, 10)
    };
    rotate(h, &refreshed.refresh_token_hash, &next).await;
    let own = SessionToEnd::Own(sessions[1].id);
    let record = samples.session_record(10);
    h.sessions().end(user_id, own, &record).await.unwrap();
    let left = ids.iter().filter(|id| **id != sessions[1].id).copied();
    assert_eq!(listed(all).await, Some(left.collect()));
    let late = SessionQuery {
        caller: refreshed.id,
        now: at(65),
        ..all
    };
    assert_eq!(listed(late).await, Some(vec![refreshed.id]));
}

pub async fn a_listed_session_shows_its_times_and_label(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session]) = user_with(h, &samples).await;
    rotate(h, &session.refresh_token_hash, &rotation(&samples, 10)).await;
    let query = query(user_id, &session, 20);
    let found = h.session_reader().live_sessions(&query).await;
    let expected = LiveSession {
        id: session.id,
        device_label: session.device_label,
        created_at: at(0),
        last_used_at: at(10),
        expires_at: at(70),
    };
    assert_eq!(found, Ok(Some(vec![expected])));
}

pub async fn only_a_live_session_may_ask_for_the_list(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session, other]) = user_with(h, &samples).await;
    let (_, [foreign]) = user_with(h, &samples).await;
    let reader = h.session_reader();
    let is_answered = async |query: SessionQuery| {
        let found = reader.live_sessions(&query).await.unwrap();
        found.is_some()
    };
    assert!(is_answered(query(user_id, &session, 59)).await);
    assert!(!is_answered(query(user_id, &session, 60)).await);
    assert!(!is_answered(query(user_id, &foreign, 10)).await);
    let own = SessionToEnd::Own(session.id);
    let record = samples.session_record(10);
    h.sessions().end(user_id, own, &record).await.unwrap();
    assert!(!is_answered(query(user_id, &session, 10)).await);
    assert!(is_answered(query(user_id, &other, 10)).await);
}

pub async fn a_waiting_refresh_sees_what_it_waited_for(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (_, [session]) = user_with(h, &samples).await;
    let mut first = lock(h, &session.refresh_token_hash).await;
    first.rotate(&rotation(&samples, 10)).await.unwrap();
    let (sessions, token) = (h.sessions(), session.refresh_token_hash);
    let second = tokio::spawn(async move {
        let tx = sessions.lock_by_token(&token).await.unwrap().unwrap();
        tx.state()
    });
    sleep(h.lock_limit() / 4).await;
    assert!(!second.is_finished(), "it did not wait for the lock");
    first.commit().await.unwrap();
    let state = second.await.unwrap();
    assert!(state.is_token_used, "it saw the state before the wait");
    assert_eq!((state.last_used_at, state.expires_at), (at(10), at(70)));
}

pub async fn waiting_too_long_for_a_session_changes_nothing(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (user_id, [session, other]) = user_with(h, &samples).await;
    let held = lock(h, &session.refresh_token_hash).await;
    let start = Instant::now();
    let sessions = h.sessions();
    let late = sessions.lock_by_token(&session.refresh_token_hash).await;
    assert_eq!(late.err(), Some(RepositoryError::Unavailable));
    assert!(start.elapsed() >= h.lock_limit() * 9 / 10);
    let own = SessionToEnd::Own(session.id);
    let record = samples.session_record(10);
    let late = sessions.end(user_id, own, &record).await;
    let unavailable = SessionStoreError::Repository(RepositoryError::Unavailable);
    assert_eq!(late, Err(unavailable));

    // Neither another session nor a plain read has to wait.
    let start = Instant::now();
    rotate(h, &other.refresh_token_hash, &rotation(&samples, 10)).await;
    let list = query(user_id, &session, 10);
    let found = h.session_reader().live_sessions(&list).await.unwrap();
    assert_eq!(found.unwrap().len(), 2);
    assert!(start.elapsed() < h.lock_limit() / 2);
    held.rollback().await.unwrap();
    assert_eq!(stored(h, &session).await, untouched(user_id, &session));
}

pub async fn of_parallel_refreshes_one_succeeds_and_the_session_ends(h: &impl SessionHarness) {
    let samples = Samples::default();
    let (_, [session]) = user_with(h, &samples).await;
    let mut tasks = JoinSet::new();
    for _ in 0..6 {
        let (sessions, token) = (h.sessions(), session.refresh_token_hash);
        let (rotation, record) = (rotation(&samples, 10), samples.session_record(10));
        tasks.spawn(async move {
            let mut tx = sessions.lock_by_token(&token).await.unwrap().unwrap();
            let decision = tx.state().decide(at(10));
            match decision {
                RefreshDecision::Rotate { .. } => tx.rotate(&rotation).await.unwrap(),
                RefreshDecision::EndForReuse => tx.end_for_reuse(&record).await.unwrap(),
                RefreshDecision::Refuse => return "refused",
            }
            tx.commit().await.unwrap();
            match decision {
                RefreshDecision::Rotate { .. } => "exchanged",
                _ => "reused",
            }
        });
    }
    let mut results = tasks.join_all().await;
    results.sort_unstable();
    let expected = [
        "exchanged",
        "refused",
        "refused",
        "refused",
        "refused",
        "reused",
    ];
    assert_eq!(results, expected);
    let stored = stored(h, &session).await;
    assert_eq!(stored.end, Some((SessionEndReason::TokenReuse, at(10))));
    assert_eq!((stored.tokens.len(), stored.records.len()), (2, 1));
}

/// Both are locked by both, so without a fixed order this would soon be a deadlock.
pub async fn of_two_sessions_ending_each_other_one_wins(h: &impl SessionHarness) {
    let samples = Samples::default();
    for _ in 0..10 {
        let (user_id, [a, b]) = user_with(h, &samples).await;
        let mut tasks = JoinSet::new();
        for (caller, target) in [(a.id, b.id), (b.id, a.id)] {
            let (sessions, record) = (h.sessions(), samples.session_record(10));
            tasks.spawn(async move {
                let chosen = SessionToEnd::Chosen { caller, target };
                sessions.end(user_id, chosen, &record).await.unwrap()
            });
        }
        let results = tasks.join_all().await;
        let count = |ending| results.iter().filter(|result| **result == ending).count();
        assert_eq!(count(SessionEnding::Ended), 1);
        assert_eq!(count(SessionEnding::CallerNotLive), 1);
        let ended = [stored(h, &a).await, stored(h, &b).await];
        let ended = ended.iter().filter(|session| session.end.is_some());
        assert_eq!(ended.count(), 1);
    }
}
