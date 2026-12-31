//! The deletion of a user with everything that belongs to them.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    AccountId, AuditEntryId, PasswordHash, Portfolio, RefreshTokenHash, SessionId, UserId,
};
use time::OffsetDateTime;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::sleep;

use super::codes::{CodeHarness, StoredCodes};
use super::sessions::{StoredSession, prepared};
use super::users::StoredUser;
use super::{manage, replace_portfolio, stored_portfolio};
use crate::UserProfile;
use crate::ports::{
    AccountError, Deletion, DeletionOrder, NewAccount, NewSession, NewUser, Rotation,
    SessionEnding, SessionQuery, SessionStart, SessionToEnd, UserDeletion, UserDeletionError,
};
use crate::test_support::samples::{Samples, at, spend};

/// An entry of the audit log, whoever it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEntry {
    pub id: AuditEntryId,
    pub action: String,
    pub user_id: Option<UserId>,
    pub session_id: Option<SessionId>,
    pub request_id: Option<String>,
    pub created_at: OffsetDateTime,
}

impl StoredEntry {
    /// What stays of it after the deletion of its user.
    pub(crate) fn without_user(self) -> Self {
        Self {
            user_id: None,
            session_id: None,
            request_id: None,
            ..self
        }
    }
}

#[async_trait]
pub trait DeletionHarness: CodeHarness {
    fn deletion(&self) -> Arc<dyn UserDeletion>;

    /// Every committed entry of the audit log, in the order of their IDs. No port reads them.
    async fn stored_entries(&self) -> Vec<StoredEntry>;
}

type Answer = Result<Deletion, UserDeletionError>;

const DELETED: Answer = Ok(Deletion::Deleted);
const UNKNOWN_USER: Answer = Ok(Deletion::UnknownUser);
const PASSWORD_CHANGED: Answer = Ok(Deletion::PasswordChanged);
const NOT_LIVE: Answer = Ok(Deletion::SessionNotLive);
const INCONSISTENT: Answer = Err(UserDeletionError::Inconsistent);
const UNAVAILABLE: Answer = Err(UserDeletionError::Unavailable);

/// Within every session of the samples, and after everything that [`person`] stores.
const NOW: i64 = 30;
const CAPITAL: i64 = 100_000;

/// A user with at least one record of every kind.
struct Person {
    user: NewUser,
    account: NewAccount,
    /// Of the registration. Live, with a used and an unused token.
    own: NewSession,
    other: NewSession,
    ended: NewSession,
    next_token: RefreshTokenHash,
    archived: Portfolio,
    active: Portfolio,
}

impl Person {
    fn sessions(&self) -> [&NewSession; 3] {
        [&self.own, &self.other, &self.ended]
    }
}

async fn person(h: &impl DeletionHarness, samples: &Samples, email: &str) -> Person {
    let user = samples.new_user(email);
    let account = NewAccount {
        user_id: user.id,
        ..samples.account()
    };
    let first = samples.portfolio(account.id, CAPITAL);
    let own = samples.session();
    let mut tx = h.registration().begin().await.unwrap();
    let records = tx.new_user().insert_user(&user).await.unwrap();
    records
        .insert_watchlist(&samples.watchlist())
        .await
        .unwrap();
    records.insert_session(&own).await.unwrap();
    records.insert_code(&samples.code(0)).await.unwrap();
    let record = samples.registration_record();
    records.record_registration(&record).await.unwrap();
    let store = tx.new_account().insert_account(account).await.unwrap();
    store.portfolios().insert(&first).await.unwrap();
    let credit = samples.initial_credit(&first);
    store.ledger().append(&[credit]).await.unwrap();
    tx.commit().await.unwrap();

    let (other, ended) = (samples.session(), samples.session());
    for session in [&other, &ended] {
        start(h, user.id, &user.password_hash, session).await;
    }
    let ending = SessionToEnd::Own(ended.id);
    let record = samples.session_record(10);
    let done = h.sessions().end(user.id, ending, &record).await;
    assert_eq!(done, Ok(SessionEnding::Ended));

    let next = samples.session();
    let mut tx = locked(h, &own.refresh_token_hash).await;
    let rotation = Rotation {
        token_id: next.refresh_token_id,
        token_hash: next.refresh_token_hash,
        issued_at: at(10),
        last_used_at: at(10),
        expires_at: own.expires_at,
    };
    tx.rotate(&rotation).await.unwrap();
    tx.commit().await.unwrap();

    let verification = h.verification();
    let tx = verification.lock_for_verification(user.id).await;
    let mut tx = tx.unwrap().unwrap();
    tx.confirm_address(&samples.code_record(20)).await.unwrap();
    tx.commit().await.unwrap();
    let resets = h.resets();
    let tx = resets.lock_for_reset(&user.email).await;
    let mut tx = tx.unwrap().unwrap();
    tx.replace_code(&samples.code(20)).await.unwrap();
    tx.count_wrong(&samples.wrong_code(20)).await.unwrap();
    tx.commit().await.unwrap();

    let active = replace_portfolio(h, samples, &first).await;
    Person {
        archived: crate::test_support::samples::archived(&first),
        user,
        account,
        own,
        other,
        ended,
        next_token: next.refresh_token_hash,
        active,
    }
}

async fn start(
    h: &impl DeletionHarness,
    user_id: UserId,
    hash: &PasswordHash,
    session: &NewSession,
) {
    let started = h.sessions().start(user_id, hash, session).await;
    assert_eq!(started, Ok(SessionStart::Started));
}

async fn locked(
    h: &impl DeletionHarness,
    token: &RefreshTokenHash,
) -> Box<dyn crate::ports::RefreshUnitOfWork> {
    h.sessions().lock_by_token(token).await.unwrap().unwrap()
}

/// Everything that can be seen of a user. Two that are equal differ in nothing.
#[derive(Debug, PartialEq)]
struct Seen {
    profile: Option<UserProfile>,
    user: Option<StoredUser>,
    codes: Option<StoredCodes>,
    sessions: Vec<Option<StoredSession>>,
    portfolios: Vec<Option<Portfolio>>,
}

async fn seen(h: &impl DeletionHarness, person: &Person) -> Seen {
    let id = person.user.id;
    let mut sessions = Vec::new();
    for session in person.sessions() {
        sessions.push(h.stored_session(session.id).await);
    }
    let mut portfolios = Vec::new();
    for portfolio in [&person.archived, &person.active] {
        let id = portfolio.data().id;
        portfolios.push(stored_portfolio(h, person.account.id, id).await);
    }
    Seen {
        profile: h.users().find_profile(id).await.unwrap(),
        user: h.stored_user(id).await,
        codes: h.stored_codes(id).await,
        sessions,
        portfolios,
    }
}

async fn assert_gone(h: &impl DeletionHarness, person: &Person) {
    let id = person.user.id;
    assert_eq!(h.users().find_profile(id).await, Ok(None));
    assert_eq!(h.stored_user(id).await, None);
    assert_eq!(h.stored_codes(id).await, None);
    let found = h.credentials().find_credentials(&person.user.email).await;
    assert!(found.unwrap().is_none());
    assert!(
        h.resets()
            .lock_for_reset(&person.user.email)
            .await
            .unwrap()
            .is_none()
    );
    let verification = h.verification();
    assert!(
        verification
            .lock_for_verification(id)
            .await
            .unwrap()
            .is_none()
    );
    for session in person.sessions() {
        assert_eq!(h.stored_session(session.id).await, None);
        let query = SessionQuery {
            user_id: id,
            caller: session.id,
            now: at(NOW),
            after: None,
            limit: 10,
        };
        assert_eq!(h.session_reader().live_sessions(&query).await, Ok(None));
    }
    let tokens = person.sessions().map(|session| session.refresh_token_hash);
    for token in tokens.iter().chain([&person.next_token]) {
        assert!(h.sessions().lock_by_token(token).await.unwrap().is_none());
    }
    assert_no_account(h, person.account.id).await;
    let persistence = h.persistence();
    for portfolio in [&person.archived, &person.active] {
        let balances = persistence.read_balances(person.account.id, portfolio.data().id);
        assert_eq!(balances.await, Err(AccountError::NotFound));
    }
    // Neither can a login that has compared the password before.
    let session = Samples::default().session();
    let sessions = h.sessions();
    let started = sessions.start(id, &person.user.password_hash, &session);
    assert_eq!(started.await, Ok(SessionStart::PasswordChanged));
}

async fn assert_no_account(h: &impl DeletionHarness, id: AccountId) {
    let begun = h.persistence().begin_for_management(id).await;
    assert_eq!(begun.err(), Some(AccountError::NotFound));
    let begun = h.persistence().begin_for_order(id).await;
    assert_eq!(begun.err(), Some(AccountError::NotFound));
}

/// What the service will ask for. Owns the hash, so that it can move to another task.
#[derive(Debug, Clone)]
struct Order {
    user_id: UserId,
    session_id: SessionId,
    compared: PasswordHash,
    entry_id: AuditEntryId,
    now: OffsetDateTime,
}

impl Order {
    /// With nothing wrong.
    fn of(samples: &Samples, person: &Person) -> Self {
        Self {
            user_id: person.user.id,
            session_id: person.own.id,
            compared: person.user.password_hash.clone(),
            entry_id: samples.id(AuditEntryId::from_uuid),
            now: at(NOW),
        }
    }

    async fn give(&self, h: &impl DeletionHarness) -> Answer {
        self.give_to(&*h.deletion()).await
    }

    async fn give_to(&self, deletion: &dyn UserDeletion) -> Answer {
        let order = DeletionOrder {
            user_id: self.user_id,
            session_id: self.session_id,
            compared: &self.compared,
            entry_id: self.entry_id,
            now: self.now,
        };
        deletion.delete(&order).await
    }

    /// Gives it in a task, and returns once that waits for a lock.
    async fn give_and_wait(&self, h: &impl DeletionHarness) -> JoinHandle<Answer> {
        let (order, deletion) = (self.clone(), h.deletion());
        let task = tokio::spawn(async move { order.give_to(&*deletion).await });
        sleep(h.lock_limit() / 4).await;
        assert!(!task.is_finished(), "it did not wait");
        task
    }
}

fn other_hash() -> PasswordHash {
    PasswordHash::from_stored("$argon2id$other".to_owned())
}

pub async fn a_deleted_user_is_gone_with_everything(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let before = seen(h, &person).await;
    // Otherwise, this case would prove nothing.
    let user = before.user.unwrap();
    assert_eq!((user.watchlists.len(), user.records.len()), (1, 1));
    let codes = before.codes.unwrap();
    assert_eq!((codes.codes.len(), codes.wrong.len()), (2, 1));
    assert_eq!(codes.records.len(), 1);
    assert_eq!(before.sessions[0].as_ref().unwrap().tokens.len(), 2);
    assert!(before.sessions.iter().all(Option::is_some));
    assert_eq!(
        before.portfolios,
        [person.archived, person.active].map(Some)
    );

    assert_eq!(Order::of(&samples, &person).give(h).await, DELETED);
    assert_gone(h, &person).await;
}

pub async fn other_users_keep_everything(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let asha = person(h, &samples, "asha@example.com").await;
    let ravi = person(h, &samples, "ravi@example.com").await;
    let before = seen(h, &ravi).await;
    let entries = h.stored_entries().await.into_iter();
    let entries: Vec<_> = entries
        .filter(|e| e.user_id == Some(ravi.user.id))
        .collect();
    assert_eq!(entries.len(), 3);

    assert_eq!(Order::of(&samples, &asha).give(h).await, DELETED);
    assert_eq!(seen(h, &ravi).await, before);
    let after = h.stored_entries().await.into_iter();
    let after: Vec<_> = after.filter(|e| e.user_id.is_some()).collect();
    assert_eq!(after, entries);
    // And can still use it.
    let tx = locked(h, &ravi.next_token).await;
    assert!(!tx.state().is_token_used && !tx.state().has_session_ended);
    tx.rollback().await.unwrap();
    assert_eq!(Order::of(&samples, &ravi).give(h).await, DELETED);
}

pub async fn entries_stay_without_the_user(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let before = h.stored_entries().await;
    let actions: Vec<_> = before.iter().map(|entry| &*entry.action).collect();
    let expected = ["USER_REGISTERED", "SESSION_REVOKED", "EMAIL_VERIFIED"];
    assert_eq!(actions, expected);
    let has_request = |entry: &StoredEntry| entry.user_id.is_some() && entry.request_id.is_some();
    assert!(before.iter().all(has_request));
    assert_eq!(before[1].session_id, Some(person.ended.id));

    let order = Order::of(&samples, &person);
    assert_eq!(order.give(h).await, DELETED);
    let mut expected: Vec<_> = before.into_iter().map(StoredEntry::without_user).collect();
    expected.push(StoredEntry {
        id: order.entry_id,
        action: "ACCOUNT_DELETED".to_owned(),
        user_id: None,
        session_id: None,
        request_id: None,
        created_at: order.now,
    });
    assert_eq!(h.stored_entries().await, expected);
}

pub async fn only_a_matching_user_session_and_hash_delete(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let asha = person(h, &samples, "asha@example.com").await;
    let ravi = person(h, &samples, "ravi@example.com").await;
    let before = (seen(h, &asha).await, seen(h, &ravi).await);
    let entries = h.stored_entries().await;
    let right = Order::of(&samples, &asha);
    let with_session = |session_id| Order {
        session_id,
        ..right.clone()
    };
    let end = asha.own.expires_at;
    for (what, order, expected) in [
        (
            "unknown user",
            Order {
                user_id: samples.id(UserId::from_uuid),
                ..right.clone()
            },
            UNKNOWN_USER,
        ),
        (
            "other hash",
            Order {
                compared: other_hash(),
                ..right.clone()
            },
            PASSWORD_CHANGED,
        ),
        (
            "unknown session",
            with_session(samples.id(SessionId::from_uuid)),
            NOT_LIVE,
        ),
        (
            "session of another user",
            with_session(ravi.own.id),
            NOT_LIVE,
        ),
        ("session that ended", with_session(asha.ended.id), NOT_LIVE),
        (
            "session that expires now",
            Order {
                now: end,
                ..right.clone()
            },
            NOT_LIVE,
        ),
    ] {
        assert_eq!(order.give(h).await, expected, "{what}");
        assert_eq!(
            (seen(h, &asha).await, seen(h, &ravi).await),
            before,
            "{what}"
        );
        assert_eq!(h.stored_entries().await, entries, "{what}");
    }
    let last = Order {
        now: end - time::Duration::microseconds(1),
        ..right
    };
    assert_eq!(last.give(h).await, DELETED);
}

/// Every combination of mistakes at once. Each must give the same answer in every adapter,
/// whatever locks it takes in between.
pub async fn the_first_check_that_fails_decides(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let asha = person(h, &samples, "asha@example.com").await;
    let ravi = person(h, &samples, "ravi@example.com").await;
    let alone = samples.id(UserId::from_uuid);
    let of_alone = samples.session();
    h.prepare_user(alone).await;
    start(h, alone, &prepared(), &of_alone).await;
    let before = (seen(h, &asha).await, seen(h, &ravi).await);
    let entries = h.stored_entries().await;
    let used = entries[0].id;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum User {
        Right,
        WithoutAccount,
        Unknown,
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Session {
        Live,
        Unknown,
        OfAnother,
        Ended,
        Expired,
    }
    let mut tried = 0;
    for user in [User::Right, User::WithoutAccount, User::Unknown] {
        for is_hash_right in [true, false] {
            for session in [
                Session::Live,
                Session::Unknown,
                Session::OfAnother,
                Session::Ended,
                Session::Expired,
            ] {
                for is_entry_free in [true, false] {
                    let (user_id, hash, live) = match user {
                        User::Right => (asha.user.id, &asha.user.password_hash, asha.own.id),
                        User::WithoutAccount => (alone, &prepared(), of_alone.id),
                        User::Unknown => {
                            let id = samples.id(UserId::from_uuid);
                            (id, &asha.user.password_hash, asha.own.id)
                        }
                    };
                    let order = Order {
                        user_id,
                        session_id: match session {
                            Session::Live | Session::Expired => live,
                            Session::Unknown => samples.id(SessionId::from_uuid),
                            Session::OfAnother => ravi.own.id,
                            Session::Ended => asha.ended.id,
                        },
                        compared: if is_hash_right {
                            hash.clone()
                        } else {
                            other_hash()
                        },
                        entry_id: if is_entry_free {
                            samples.id(AuditEntryId::from_uuid)
                        } else {
                            used
                        },
                        now: if session == Session::Expired {
                            asha.own.expires_at
                        } else {
                            at(NOW)
                        },
                    };
                    let expected = if user == User::Unknown {
                        UNKNOWN_USER
                    } else if user == User::WithoutAccount {
                        INCONSISTENT
                    } else if !is_hash_right {
                        PASSWORD_CHANGED
                    } else if session != Session::Live {
                        NOT_LIVE
                    } else if !is_entry_free {
                        INCONSISTENT
                    } else {
                        // The only one without a mistake.
                        continue;
                    };
                    let what = format!("{user:?} {is_hash_right} {session:?} {is_entry_free}");
                    assert_eq!(order.give(h).await, expected, "{what}");
                    assert_eq!(h.stored_entries().await, entries, "{what}");
                    tried += 1;
                }
            }
        }
    }
    assert_eq!(tried, 59);
    assert_eq!((seen(h, &asha).await, seen(h, &ravi).await), before);
    assert!(h.stored_codes(alone).await.is_some());
    assert!(h.stored_session(of_alone.id).await.is_some());
    assert_eq!(Order::of(&samples, &asha).give(h).await, DELETED);
}

/// The locks have an order of their own. An answer waits for the locks before its check, and
/// for no other.
pub async fn a_lock_delays_only_the_checks_behind_it(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let alone = samples.id(UserId::from_uuid);
    let of_alone = samples.session();
    h.prepare_user(alone).await;
    start(h, alone, &prepared(), &of_alone).await;
    let right = Order::of(&samples, &person);
    let unknown_session = samples.id(SessionId::from_uuid);
    let wrong_hash = Order {
        compared: other_hash(),
        session_id: unknown_session,
        ..right.clone()
    };
    let wrong_session = Order {
        session_id: unknown_session,
        ..right.clone()
    };
    let unknown = Order {
        user_id: samples.id(UserId::from_uuid),
        ..wrong_hash.clone()
    };
    let without_account = Order {
        user_id: alone,
        ..wrong_hash.clone()
    };

    // A session, not even the one of the order.
    let session = locked(h, &person.other.refresh_token_hash).await;
    let own = locked(h, &of_alone.refresh_token_hash).await;
    assert_eq!(unknown.give(h).await, UNKNOWN_USER);
    assert_eq!(without_account.give(h).await, INCONSISTENT);
    assert_eq!(wrong_hash.give(h).await, PASSWORD_CHANGED);
    assert_eq!(wrong_session.give(h).await, UNAVAILABLE);
    session.rollback().await.unwrap();
    own.rollback().await.unwrap();

    let user = h.resets().lock_for_reset(&person.user.email).await;
    let user = user.unwrap().unwrap();
    assert_eq!(unknown.give(h).await, UNKNOWN_USER);
    assert_eq!(without_account.give(h).await, INCONSISTENT);
    assert_eq!(wrong_hash.give(h).await, UNAVAILABLE);
    user.rollback().await.unwrap();

    let account = manage(&*h.persistence(), person.account.id).await;
    assert_eq!(unknown.give(h).await, UNKNOWN_USER);
    assert_eq!(without_account.give(h).await, INCONSISTENT);
    assert_eq!(wrong_hash.give(h).await, UNAVAILABLE);
    account.rollback().await.unwrap();

    assert_eq!(wrong_hash.give(h).await, PASSWORD_CHANGED);
    assert_eq!(wrong_session.give(h).await, NOT_LIVE);
    assert_eq!(right.give(h).await, DELETED);
}

pub async fn a_user_without_an_account_is_not_deleted(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let user_id = samples.id(UserId::from_uuid);
    let session = samples.session();
    h.prepare_user(user_id).await;
    start(h, user_id, &prepared(), &session).await;
    let before = h.stored_codes(user_id).await;
    let order = Order {
        user_id,
        session_id: session.id,
        compared: prepared(),
        entry_id: samples.id(AuditEntryId::from_uuid),
        now: at(NOW),
    };
    assert_eq!(order.give(h).await, INCONSISTENT);
    assert!(before.is_some());
    assert_eq!(h.stored_codes(user_id).await, before);
    assert!(h.stored_session(session.id).await.is_some());
    assert_eq!(h.stored_entries().await, []);
}

pub async fn an_entry_id_in_use_deletes_nothing(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let asha = person(h, &samples, "asha@example.com").await;
    let ravi = person(h, &samples, "ravi@example.com").await;
    let first = Order::of(&samples, &ravi);
    assert_eq!(first.give(h).await, DELETED);
    let before = seen(h, &asha).await;
    let entries = h.stored_entries().await;
    // Of the user, and of somebody who is gone.
    let own = entries.iter().find(|e| e.user_id == Some(asha.user.id));
    for entry_id in [own.unwrap().id, first.entry_id] {
        let order = Order {
            entry_id,
            ..Order::of(&samples, &asha)
        };
        assert_eq!(order.give(h).await, INCONSISTENT);
        assert_eq!(seen(h, &asha).await, before);
        assert_eq!(h.stored_entries().await, entries);
    }
    assert_eq!(Order::of(&samples, &asha).give(h).await, DELETED);
}

pub async fn a_second_deletion_finds_nobody(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let order = Order::of(&samples, &person);
    assert_eq!(order.give(h).await, DELETED);
    let entries = h.stored_entries().await;
    // With the same ID, and as a new request.
    assert_eq!(order.give(h).await, UNKNOWN_USER);
    assert_eq!(Order::of(&samples, &person).give(h).await, UNKNOWN_USER);
    assert_eq!(h.stored_entries().await, entries);
}

pub async fn of_parallel_deletions_one_succeeds(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let entries = h.stored_entries().await.len();
    let mut tasks = JoinSet::new();
    for _ in 0..4 {
        let (order, deletion) = (Order::of(&samples, &person), h.deletion());
        tasks.spawn(async move { order.give_to(&*deletion).await });
    }
    let answers = tasks.join_all().await;
    let deleted = answers.iter().filter(|answer| **answer == DELETED);
    assert_eq!(deleted.count(), 1, "{answers:?}");
    let unknown = answers.iter().filter(|answer| **answer == UNKNOWN_USER);
    assert_eq!(unknown.count(), 3, "{answers:?}");
    assert_eq!(h.stored_entries().await.len(), entries + 1);
    assert_gone(h, &person).await;
}

pub async fn a_deletion_sees_what_it_waited_for(h: &impl DeletionHarness) {
    let samples = Samples::default();
    // A reset, which may also fail.
    for (email, is_stored, expected) in [
        ("asha@example.com", true, PASSWORD_CHANGED),
        ("ravi@example.com", false, DELETED),
    ] {
        let person = person(h, &samples, email).await;
        let resets = h.resets();
        let tx = resets.lock_for_reset(&person.user.email).await;
        let mut tx = tx.unwrap().unwrap();
        let record = samples.code_record(NOW);
        tx.replace_password(&other_hash(), &record).await.unwrap();
        let waiting = Order::of(&samples, &person).give_and_wait(h).await;
        if is_stored {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        assert_eq!(waiting.await.unwrap(), expected);
        let is_stored = h.stored_user(person.user.id).await.is_some();
        assert_eq!(is_stored, expected != DELETED);
    }
    // The end of the own session, or of another.
    for (email, is_own, expected) in [
        ("mina@example.com", true, NOT_LIVE),
        ("noor@example.com", false, DELETED),
    ] {
        let person = person(h, &samples, email).await;
        let token = if is_own {
            person.next_token
        } else {
            person.other.refresh_token_hash
        };
        let mut tx = locked(h, &token).await;
        tx.end_for_reuse(&samples.session_record(NOW))
            .await
            .unwrap();
        let waiting = Order::of(&samples, &person).give_and_wait(h).await;
        tx.commit().await.unwrap();
        assert_eq!(waiting.await.unwrap(), expected);
    }
    // A change of the account.
    let person = person(h, &samples, "omar@example.com").await;
    let mut tx = manage(&*h.persistence(), person.account.id).await;
    let next = spend(&person.active, 1);
    let version = person.active.data().version;
    let saved = tx.store().portfolios().save(&next, version).await;
    saved.unwrap();
    let waiting = Order::of(&samples, &person).give_and_wait(h).await;
    tx.commit().await.unwrap();
    assert_eq!(waiting.await.unwrap(), DELETED);
    assert_gone(h, &person).await;
}

pub async fn waiting_too_long_deletes_nothing(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let before = seen(h, &person).await;
    let entries = h.stored_entries().await;
    let order = Order::of(&samples, &person);

    let account = manage(&*h.persistence(), person.account.id).await;
    assert_eq!(order.give(h).await, UNAVAILABLE);
    account.rollback().await.unwrap();
    assert_eq!(seen(h, &person).await, before);

    let user = h.resets().lock_for_reset(&person.user.email).await;
    let user = user.unwrap().unwrap();
    assert_eq!(order.give(h).await, UNAVAILABLE);
    user.rollback().await.unwrap();
    assert_eq!(seen(h, &person).await, before);

    // Each of them, also the one that has ended.
    for session in person.sessions() {
        let session = locked(h, &session.refresh_token_hash).await;
        assert_eq!(order.give(h).await, UNAVAILABLE);
        session.rollback().await.unwrap();
        assert_eq!(seen(h, &person).await, before);
    }
    assert_eq!(h.stored_entries().await, entries);
    // It has kept no lock of its own.
    assert_eq!(order.give(h).await, DELETED);
}

pub async fn the_address_is_free_afterwards(h: &impl DeletionHarness) {
    let samples = Samples::default();
    let first = person(h, &samples, "asha@example.com").await;
    assert_eq!(Order::of(&samples, &first).give(h).await, DELETED);
    let user = samples.new_user("Asha@Example.com");
    let mut tx = h.registration().begin().await.unwrap();
    assert!(tx.new_user().insert_user(&user).await.is_ok());
    tx.commit().await.unwrap();

    let expected = StoredCodes::new(user.password_hash.reveal());
    assert_eq!(h.stored_codes(user.id).await, Some(expected));
    let stored = h.stored_user(user.id).await.unwrap();
    assert!(stored.watchlists.is_empty() && stored.sessions.is_empty());
    assert!(stored.records.is_empty());
    let found = h.credentials().find_credentials(&first.user.email).await;
    assert_eq!(found.unwrap().unwrap().user.id, user.id);
    assert_eq!(h.stored_user(first.user.id).await, None);
}
