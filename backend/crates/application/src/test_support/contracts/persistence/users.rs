//! New users and the records that are created together with them.

use async_trait::async_trait;
use domain::{UserId, WatchlistId};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::sleep;

use super::{DUPLICATE, PersistenceHarness, WRONG_ACCOUNT};
use crate::UserProfile;
use crate::ports::{
    CommitError, NewAccount, NewSession, NewUser, RegistrationRecord, RegistrationUnitOfWork,
    RepositoryError, UserReader,
};
use crate::test_support::samples::Samples;

/// What is stored for a user but cannot be read through any port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredUser {
    pub password_hash: String,
    pub notice_version: String,
    pub watchlists: Vec<(WatchlistId, String)>,
    pub sessions: Vec<NewSession>,
    pub records: Vec<RegistrationRecord>,
}

#[async_trait]
pub trait UserHarness: PersistenceHarness {
    fn users(&self) -> std::sync::Arc<dyn UserReader>;

    /// The committed records of a user, or `None` without the user.
    async fn stored_user(&self, id: UserId) -> Option<StoredUser>;
}

async fn begin(h: &impl UserHarness) -> Box<dyn RegistrationUnitOfWork> {
    h.registration().begin().await.unwrap()
}

/// Stores the user with one record of each kind, but neither account nor commit.
async fn insert(
    tx: &mut dyn RegistrationUnitOfWork,
    samples: &Samples,
    user: &NewUser,
) -> StoredUser {
    let (watchlist, session) = (samples.watchlist(), samples.session());
    let record = samples.registration_record();
    let own = tx.new_user().insert_user(user).await.unwrap();
    own.insert_watchlist(&watchlist).await.unwrap();
    own.insert_session(&session).await.unwrap();
    own.record_registration(&record).await.unwrap();
    StoredUser {
        password_hash: user.password_hash.reveal().to_owned(),
        notice_version: user.notice_version.to_owned(),
        watchlists: vec![(watchlist.id, watchlist.name.to_owned())],
        sessions: vec![session],
        records: vec![record],
    }
}

fn account_of(samples: &Samples, user: &NewUser) -> NewAccount {
    NewAccount {
        user_id: user.id,
        ..samples.account()
    }
}

async fn assert_absent(h: &impl UserHarness, user: &NewUser) {
    assert_eq!(h.users().find_profile(user.id).await, Ok(None));
    assert_eq!(h.stored_user(user.id).await, None);
}

pub async fn a_user_is_stored_with_every_record(h: &impl UserHarness) {
    let samples = Samples::default();
    let mut without_name = samples.new_user("ravi@example.com");
    without_name.name = None;
    for user in [samples.new_user("Asha.Rao@Example.com"), without_name] {
        let account = account_of(&samples, &user);
        let mut tx = begin(h).await;
        let expected = insert(&mut *tx, &samples, &user).await;
        assert!(tx.new_account().insert_account(account).await.is_ok());
        assert_absent(h, &user).await;
        tx.commit().await.unwrap();

        assert_eq!(h.stored_user(user.id).await, Some(expected));
        let profile = UserProfile {
            id: user.id,
            // As it was entered.
            email: user.email,
            is_email_verified: false,
            name: user.name,
            created_at: user.created_at,
        };
        let found = h.users().find_profile(user.id).await;
        assert_eq!(found, Ok(Some(profile)));
        let begun = h.persistence().begin_for_management(account.id).await;
        begun.unwrap().rollback().await.unwrap();
    }
}

pub async fn an_unfinished_user_leaves_nothing(h: &impl UserHarness) {
    let samples = Samples::default();
    let user = samples.new_user("asha@example.com");
    for drop_it in [true, false] {
        let mut tx = begin(h).await;
        insert(&mut *tx, &samples, &user).await;
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        assert_absent(h, &user).await;
    }
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &user).await;
    tx.commit().await.unwrap();
    assert!(h.stored_user(user.id).await.is_some());
}

pub async fn a_failure_after_the_user_stores_nothing(h: &impl UserHarness) {
    let samples = Samples::default();
    let user = samples.new_user("asha@example.com");
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &user).await;
    // Refused in every adapter: the transaction has a user already.
    let again = tx.new_user().insert_user(&user).await;
    assert_eq!(again.err(), Some(RepositoryError::Duplicate));
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert_absent(h, &user).await;
}

pub async fn an_address_is_used_once_in_whatever_case(h: &impl UserHarness) {
    let samples = Samples::default();
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &samples.new_user("Asha@example.com")).await;
    tx.commit().await.unwrap();
    for email in ["Asha@example.com", "asha@example.com", "ASHA@EXAMPLE.COM"] {
        let user = samples.new_user(email);
        let mut tx = begin(h).await;
        let inserted = tx.new_user().insert_user(&user).await;
        assert_eq!(inserted.map(|_| ()), DUPLICATE, "{email}");
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        assert_absent(h, &user).await;
    }
}

pub async fn a_transaction_creates_one_user_and_only_their_account(h: &impl UserHarness) {
    let samples = Samples::default();
    let existing = samples.account();
    h.prepare_user(existing.user_id).await;
    let (first, second) = (
        samples.new_user("asha@example.com"),
        samples.new_user("ravi@example.com"),
    );
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &first).await;
    let inserted = tx.new_user().insert_user(&second).await;
    assert_eq!(inserted.map(|_| ()), DUPLICATE);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));

    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &first).await;
    let opened = tx.new_account().insert_account(existing).await;
    assert_eq!(opened.map(|_| ()), WRONG_ACCOUNT);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));

    // Not after an account either, whoever has it.
    let mut tx = begin(h).await;
    assert!(tx.new_account().insert_account(existing).await.is_ok());
    let inserted = tx.new_user().insert_user(&first).await;
    assert_eq!(inserted.map(|_| ()), DUPLICATE);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    for user in [first, second] {
        assert_absent(h, &user).await;
    }
}

pub async fn an_unknown_user_has_no_profile(h: &impl UserHarness) {
    let samples = Samples::default();
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &samples.new_user("asha@example.com")).await;
    tx.commit().await.unwrap();
    let unknown = samples.id(UserId::from_uuid);
    assert_eq!(h.users().find_profile(unknown).await, Ok(None));
}

pub async fn parallel_registrations_of_an_address_store_one_user(h: &impl UserHarness) {
    let samples = Samples::default();
    let mut tasks = JoinSet::new();
    // As many as may use the database at the same time.
    for email in ["asha@example.com", "Asha@Example.com", "ASHA@example.com"].repeat(2) {
        let (user, registration) = (samples.new_user(email), h.registration());
        let overlap = h.lock_limit() / 10;
        tasks.spawn(async move {
            let mut tx = registration.begin().await.unwrap();
            let inserted = tx.new_user().insert_user(&user).await.map(|_| ());
            if inserted.is_ok() {
                // Lets the others try while this one is not committed.
                sleep(overlap).await;
                tx.commit().await.unwrap();
            }
            (user, inserted)
        });
    }
    let mut stored = 0;
    for (user, inserted) in tasks.join_all().await {
        let exists = h.stored_user(user.id).await.is_some();
        assert_eq!(inserted, if exists { Ok(()) } else { DUPLICATE });
        stored += usize::from(exists);
    }
    assert_eq!(stored, 1);
}

pub async fn an_address_is_free_again_after_a_rollback(h: &impl UserHarness) {
    let samples = Samples::default();
    let first = samples.new_user("asha@example.com");
    let second = samples.new_user("asha@example.com");
    let mut tx = begin(h).await;
    insert(&mut *tx, &samples, &first).await;

    let (registration, user) = (h.registration(), second.clone());
    let (started, has_started) = oneshot::channel();
    let waiting = tokio::spawn(async move {
        let mut tx = registration.begin().await.unwrap();
        started.send(()).unwrap();
        let inserted = tx.new_user().insert_user(&user).await;
        assert!(inserted.is_ok());
        tx.commit().await.unwrap();
    });
    has_started.await.unwrap();
    sleep(h.lock_limit() / 4).await;
    assert!(!waiting.is_finished(), "it did not wait for the other one");
    tx.rollback().await.unwrap();
    waiting.await.unwrap();
    assert_absent(h, &first).await;
    assert!(h.stored_user(second.id).await.is_some());
}
