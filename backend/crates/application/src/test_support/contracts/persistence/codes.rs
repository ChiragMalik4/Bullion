//! Codes sent by email, wrong attempts, and what a right code changes.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    CodeDecision, CodePurpose, EmailAddress, EmailCodeId, PasswordHash, SessionEndReason, UserId,
};
use time::OffsetDateTime;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

use super::NOT_WRITABLE;
use super::sessions::SessionHarness;
use crate::ports::{
    CodeRecord, CommitError, NewCode, NewSession, NewUser, RepositoryError, ResetStore,
    ResetUnitOfWork, SessionStart, SessionToEnd, VerificationStore, VerificationUnitOfWork,
    WrongCode,
};
use crate::test_support::samples::{Samples, at};

/// What can change about a user, and everything about their codes. In the order of the IDs, which
/// is that of the creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCodes {
    pub password_hash: String,
    pub verified_at: Option<OffsetDateTime>,
    pub codes: Vec<StoredCode>,
    pub wrong: Vec<(CodePurpose, WrongCode)>,
    /// The audit entries about codes, with their actions.
    pub records: Vec<(String, CodeRecord)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCode {
    pub id: EmailCodeId,
    pub purpose: CodePurpose,
    pub hash: [u8; 32],
    pub created_at: OffsetDateTime,
    pub ended_at: Option<OffsetDateTime>,
}

impl StoredCodes {
    pub fn new(password_hash: &str) -> Self {
        Self {
            password_hash: password_hash.to_owned(),
            verified_at: None,
            codes: Vec::new(),
            wrong: Vec::new(),
            records: Vec::new(),
        }
    }
}

#[async_trait]
pub trait CodeHarness: SessionHarness {
    fn verification(&self) -> Arc<dyn VerificationStore>;

    fn resets(&self) -> Arc<dyn ResetStore>;

    /// The committed state. No port reads all of it.
    async fn stored_codes(&self, id: UserId) -> Option<StoredCodes>;
}

/// A user as a registration stores them, with their first code if there is one.
async fn registered(
    h: &impl CodeHarness,
    samples: &Samples,
    email: &str,
    code: Option<&NewCode>,
) -> NewUser {
    let user = samples.new_user(email);
    let mut tx = h.registration().begin().await.unwrap();
    let own = tx.new_user().insert_user(&user).await.unwrap();
    if let Some(code) = code {
        own.insert_code(code).await.unwrap();
    }
    tx.commit().await.unwrap();
    user
}

async fn verifying(h: &impl CodeHarness, user: &NewUser) -> Box<dyn VerificationUnitOfWork> {
    let locked = h.verification().lock_for_verification(user.id).await;
    locked.unwrap().unwrap()
}

async fn resetting(h: &impl CodeHarness, user: &NewUser) -> Box<dyn ResetUnitOfWork> {
    let locked = h.resets().lock_for_reset(&user.email).await;
    locked.unwrap().unwrap()
}

async fn start(h: &impl CodeHarness, user: &NewUser, session: &NewSession) {
    let started = h.sessions();
    let started = started.start(user.id, &user.password_hash, session).await;
    assert_eq!(started, Ok(SessionStart::Started));
}

async fn stored(h: &impl CodeHarness, user: &NewUser) -> StoredCodes {
    h.stored_codes(user.id).await.unwrap()
}

fn code(purpose: CodePurpose, code: &NewCode, ended_at: Option<OffsetDateTime>) -> StoredCode {
    StoredCode {
        id: code.id,
        purpose,
        hash: *code.hash.as_bytes(),
        created_at: code.created_at,
        ended_at,
    }
}

const VERIFY: CodePurpose = CodePurpose::VerifyEmail;
const RESET: CodePurpose = CodePurpose::ResetPassword;

/// Another code for a purpose, committed.
macro_rules! send {
    ($h:expr, $begin:ident, $user:expr, $code:expr) => {{
        let mut tx = $begin($h, $user).await;
        tx.replace_code($code).await.unwrap();
        tx.commit().await.unwrap();
    }};
}

pub async fn the_first_code_is_stored_with_the_registration(h: &impl CodeHarness) {
    let samples = Samples::default();
    let first = samples.code(0);
    let user = registered(h, &samples, "asha@example.com", Some(&first)).await;
    let mut expected = StoredCodes::new(user.password_hash.reveal());
    let without = registered(h, &samples, "ravi@example.com", None).await;
    assert_eq!(stored(h, &without).await, expected);
    expected.codes = vec![code(VERIFY, &first, None)];
    assert_eq!(stored(h, &user).await, expected);

    let tx = verifying(h, &user).await;
    assert_eq!(tx.user().id, user.id);
    assert_eq!(tx.user().email, user.email);
    let active = tx.codes().history.active().unwrap();
    assert_eq!(active.hash.as_bytes(), first.hash.as_bytes());
    assert_eq!(active.issued_at, at(0));
    assert_eq!(tx.codes().emails, [at(0)]);
    tx.rollback().await.unwrap();
}

pub async fn another_code_ends_the_one_before_and_keeps_the_attempts(h: &impl CodeHarness) {
    let samples = Samples::default();
    let [first, second, reset, last] = [0, 10, 20, 30].map(|second| samples.code(second));
    let user = registered(h, &samples, "asha@example.com", Some(&first)).await;
    let wrong = samples.wrong_code(5);
    let mut tx = verifying(h, &user).await;
    tx.count_wrong(&wrong).await.unwrap();
    tx.commit().await.unwrap();
    send!(h, verifying, &user, &second);
    // One for the other purpose touches neither the code nor the attempts of this one.
    send!(h, resetting, &user, &reset);
    send!(h, verifying, &user, &last);

    let stored = stored(h, &user).await;
    let expected = [
        code(VERIFY, &first, Some(at(10))),
        code(VERIFY, &second, Some(at(30))),
        code(RESET, &reset, None),
        code(VERIFY, &last, None),
    ];
    assert_eq!(stored.codes, expected);
    assert_eq!(stored.wrong, [(VERIFY, wrong)]);
    assert_eq!((stored.verified_at, stored.records), (None, vec![]));
}

pub async fn each_purpose_has_its_own_codes_and_attempts(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    let (to_verify, to_reset) = (samples.code(1), samples.code(2));
    send!(h, verifying, &user, &to_verify);
    send!(h, resetting, &user, &to_reset);
    let mut tx = verifying(h, &user).await;
    tx.count_wrong(&samples.wrong_code(3)).await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = resetting(h, &user).await;
    for second in [4, 5] {
        tx.count_wrong(&samples.wrong_code(second)).await.unwrap();
    }
    tx.commit().await.unwrap();

    let tx = verifying(h, &user).await;
    let codes = tx.codes().clone();
    tx.rollback().await.unwrap();
    let hash = codes.history.active().unwrap().hash;
    assert_eq!(hash.as_bytes(), to_verify.hash.as_bytes());
    assert_eq!(codes.history.wrong_attempts(), [at(3)]);
    // The emails of both go to the same address.
    assert_eq!(codes.emails, [at(2), at(1)]);

    // In whatever case the address is written.
    let shouted = EmailAddress::parse("ASHA@EXAMPLE.COM").unwrap();
    let tx = h.resets().lock_for_reset(&shouted).await.unwrap().unwrap();
    assert_eq!((tx.user_id(), tx.address()), (user.id, &user.email));
    let codes = tx.codes().clone();
    tx.rollback().await.unwrap();
    let hash = codes.history.active().unwrap().hash;
    assert_eq!(hash.as_bytes(), to_reset.hash.as_bytes());
    assert_eq!(codes.history.wrong_attempts(), [at(5), at(4)]);
    assert_eq!(codes.emails, [at(2), at(1)]);
}

pub async fn a_right_code_verifies_the_address_once(h: &impl CodeHarness) {
    let samples = Samples::default();
    let first = samples.code(0);
    let user = registered(h, &samples, "asha@example.com", Some(&first)).await;
    let reset = samples.code(1);
    send!(h, resetting, &user, &reset);
    let record = samples.code_record(10);
    let mut tx = verifying(h, &user).await;
    assert!(!tx.user().is_email_verified);
    tx.confirm_address(&record).await.unwrap();
    // Not before the commit.
    let profile = h.users().find_profile(user.id).await.unwrap().unwrap();
    assert!(!profile.is_email_verified);
    tx.commit().await.unwrap();

    let stored_now = stored(h, &user).await;
    let expected = StoredCodes {
        verified_at: Some(at(10)),
        codes: vec![
            code(VERIFY, &first, Some(at(10))),
            code(RESET, &reset, None),
        ],
        records: vec![("EMAIL_VERIFIED".to_owned(), record)],
        ..StoredCodes::new(user.password_hash.reveal())
    };
    assert_eq!(stored_now, expected);
    let profile = h.users().find_profile(user.id).await.unwrap().unwrap();
    assert!(profile.is_email_verified);
    let found = h.credentials().find_credentials(&user.email).await;
    assert!(found.unwrap().unwrap().user.is_email_verified);

    // A second time, even with another code.
    send!(h, verifying, &user, &samples.code(20));
    let before = stored(h, &user).await;
    let mut tx = verifying(h, &user).await;
    assert!(tx.user().is_email_verified);
    let again = tx.confirm_address(&samples.code_record(30)).await;
    assert_eq!(again, NOT_WRITABLE);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert_eq!(stored(h, &user).await, before);
}

/// Also those that have expired, which a clock that is set back would revive.
pub async fn a_reset_replaces_the_password_and_ends_every_session(h: &impl CodeHarness) {
    let samples = Samples::default();
    let first = samples.code(0);
    let user = registered(h, &samples, "asha@example.com", Some(&first)).await;
    let other = registered(h, &samples, "ravi@example.com", None).await;
    let mut own: Vec<_> = (0..4).map(|_| samples.session()).collect();
    own[2].expires_at = at(5);
    // Not in the order of their IDs.
    for index in [3, 0, 2, 1] {
        start(h, &user, &own[index]).await;
    }
    let foreign = samples.session();
    start(h, &other, &foreign).await;
    let logout = SessionToEnd::Own(own[1].id);
    let (sessions, end) = (h.sessions(), samples.session_record(3));
    sessions.end(user.id, logout, &end).await.unwrap();
    let mut expected = Vec::new();
    for session in &own {
        expected.push(h.stored_session(session.id).await.unwrap());
    }
    let untouched = h.stored_session(foreign.id).await;

    let to_reset = samples.code(6);
    send!(h, resetting, &user, &to_reset);
    let (hash, record) = (
        PasswordHash::from_stored("$argon2id$new".to_owned()),
        samples.code_record(10),
    );
    let mut tx = resetting(h, &user).await;
    tx.replace_password(&hash, &record).await.unwrap();
    tx.commit().await.unwrap();

    let expected_codes = StoredCodes {
        codes: vec![
            code(VERIFY, &first, None),
            code(RESET, &to_reset, Some(at(10))),
        ],
        // One, however many sessions end.
        records: vec![("PASSWORD_RESET".to_owned(), record)],
        ..StoredCodes::new("$argon2id$new")
    };
    assert_eq!(stored(h, &user).await, expected_codes);
    for (index, session) in own.iter().enumerate() {
        let expected = &mut expected[index];
        // The one that had ended keeps its reason and time.
        if index != 1 {
            expected.end = Some((SessionEndReason::PasswordReset, at(10)));
        }
        assert_eq!(
            h.stored_session(session.id).await.as_ref(),
            Some(&*expected)
        );
    }
    assert_eq!(h.stored_session(foreign.id).await, untouched);
    let unchanged = StoredCodes::new(other.password_hash.reveal());
    assert_eq!(stored(h, &other).await, unchanged);
    let found = h.credentials().find_credentials(&user.email).await;
    let found = found.unwrap().unwrap();
    assert_eq!(found.password_hash.reveal(), "$argon2id$new");
    assert!(!found.user.is_email_verified);
}

pub async fn without_an_active_code_nothing_changes(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    let session = samples.session();
    start(h, &user, &session).await;
    let before = (stored(h, &user).await, h.stored_session(session.id).await);
    let hash = PasswordHash::from_stored("$argon2id$new".to_owned());
    // The code of the other purpose does not help.
    for has_other in [false, true] {
        let mut tx = verifying(h, &user).await;
        let refused = tx.confirm_address(&samples.code_record(1)).await;
        assert_eq!(refused, NOT_WRITABLE, "{has_other}");
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        if !has_other {
            let mut tx = resetting(h, &user).await;
            let refused = tx.replace_password(&hash, &samples.code_record(1)).await;
            assert_eq!(refused, NOT_WRITABLE);
            assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
            let now = (stored(h, &user).await, h.stored_session(session.id).await);
            assert_eq!(now, before);
            send!(h, resetting, &user, &samples.code(2));
        }
    }
    let now = stored(h, &user).await;
    assert_eq!((now.verified_at, now.records.len()), (None, 0));
}

pub async fn an_unfinished_change_of_a_user_stores_nothing(h: &impl CodeHarness) {
    let samples = Samples::default();
    let first = samples.code(0);
    let user = registered(h, &samples, "asha@example.com", Some(&first)).await;
    send!(h, resetting, &user, &samples.code(1));
    let session = samples.session();
    start(h, &user, &session).await;
    let before = (stored(h, &user).await, h.stored_session(session.id).await);
    let hash = PasswordHash::from_stored("$argon2id$new".to_owned());
    for drop_it in [true, false] {
        let mut tx = verifying(h, &user).await;
        tx.count_wrong(&samples.wrong_code(2)).await.unwrap();
        tx.confirm_address(&samples.code_record(2)).await.unwrap();
        tx.replace_code(&samples.code(2)).await.unwrap();
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        let mut tx = resetting(h, &user).await;
        let record = samples.code_record(2);
        tx.count_wrong(&samples.wrong_code(2)).await.unwrap();
        tx.replace_password(&hash, &record).await.unwrap();
        tx.replace_code(&samples.code(2)).await.unwrap();
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        let now = (stored(h, &user).await, h.stored_session(session.id).await);
        assert_eq!(now, before);
    }
}

pub async fn an_unknown_user_or_address_locks_nothing(h: &impl CodeHarness) {
    let samples = Samples::default();
    let _user = registered(h, &samples, "asha@example.com", None).await;
    let unknown = samples.id(UserId::from_uuid);
    let locked = h.verification().lock_for_verification(unknown).await;
    assert!(locked.unwrap().is_none());
    let unknown = EmailAddress::parse("nobody@example.com").unwrap();
    let locked = h.resets().lock_for_reset(&unknown).await;
    assert!(locked.unwrap().is_none());
}

/// More than can count, and in no order.
pub async fn only_the_latest_attempts_and_emails_are_read(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    let mut tx = resetting(h, &user).await;
    for second in 0..25 {
        // 7 and 25 have no common divisor, so each second comes once.
        let second = second * 7 % 25;
        tx.count_wrong(&samples.wrong_code(second)).await.unwrap();
    }
    for second in 0..12 {
        let second = second * 5 % 12;
        tx.replace_code(&samples.code(second)).await.unwrap();
    }
    tx.commit().await.unwrap();
    let tx = resetting(h, &user).await;
    let wrong: Vec<_> = (5..25).rev().map(at).collect();
    assert_eq!(tx.codes().history.wrong_attempts(), wrong);
    let emails: Vec<_> = (2..12).rev().map(at).collect();
    assert_eq!(tx.codes().emails, emails);
    tx.rollback().await.unwrap();
}

pub async fn a_waiting_transaction_sees_the_codes_it_waited_for(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    let mut first = verifying(h, &user).await;
    let next = samples.code(10);
    first.replace_code(&next).await.unwrap();
    first.count_wrong(&samples.wrong_code(11)).await.unwrap();
    first
        .confirm_address(&samples.code_record(12))
        .await
        .unwrap();
    first.replace_code(&samples.code(13)).await.unwrap();
    let (store, id) = (h.verification(), user.id);
    let second = tokio::spawn(async move {
        let tx = store.lock_for_verification(id).await.unwrap().unwrap();
        (tx.codes().clone(), tx.user().is_email_verified)
    });
    sleep(h.lock_limit() / 4).await;
    assert!(!second.is_finished(), "it did not wait for the lock");
    first.commit().await.unwrap();
    let (codes, is_verified) = second.await.unwrap();
    assert!(is_verified, "it saw the user before the wait");
    let active = codes.history.active().unwrap();
    assert_eq!(active.issued_at, at(13), "it saw the code before the wait");
    assert_eq!(codes.history.wrong_attempts(), [at(11)]);
    assert_eq!(codes.emails, [at(13), at(10)]);
}

pub async fn waiting_too_long_for_a_user_changes_nothing(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    let other = registered(h, &samples, "ravi@example.com", None).await;
    // Logs in to the database, which would take time below.
    let found = h.credentials().find_credentials(&user.email).await;
    assert!(found.unwrap().is_some());
    send!(h, resetting, &other, &samples.code(0));
    let held = resetting(h, &user).await;
    // One lock for both purposes.
    let start = Instant::now();
    let late = h.verification().lock_for_verification(user.id).await;
    assert_eq!(late.err(), Some(RepositoryError::Unavailable));
    assert!(start.elapsed() >= h.lock_limit() * 9 / 10);
    // Neither another user nor a plain read has to wait.
    let start = Instant::now();
    send!(h, resetting, &other, &samples.code(1));
    let found = h.credentials().find_credentials(&user.email).await;
    assert!(found.unwrap().is_some());
    assert!(start.elapsed() < h.lock_limit() / 2);
    held.rollback().await.unwrap();
    verifying(h, &user).await.rollback().await.unwrap();
}

/// Each guesses once, as a service does. As many as may use the database at the same time.
pub async fn parallel_guesses_never_exceed_the_limit(h: &impl CodeHarness) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    send!(h, resetting, &user, &samples.code(0));
    let mut tasks = JoinSet::new();
    for _ in 0..6 {
        let (store, email) = (h.resets(), user.email.clone());
        let wrong = samples.wrong_code(1);
        tasks.spawn(async move {
            let mut tx = store.lock_for_reset(&email).await.unwrap().unwrap();
            let decision = tx.codes().history.clone().attempt(false, at(1));
            if decision == CodeDecision::CountAsWrong {
                tx.count_wrong(&wrong).await.unwrap();
                tx.commit().await.unwrap();
            }
            decision
        });
    }
    let results = tasks.join_all().await;
    let counted = results.iter().filter(|d| **d == CodeDecision::CountAsWrong);
    assert_eq!(counted.count(), 5);
    assert_eq!(stored(h, &user).await.wrong.len(), 5);
}

/// Starts a session while a reset is not finished. What the login compared was right then.
async fn login_during_a_reset(h: &impl CodeHarness, is_stored: bool) {
    let samples = Samples::default();
    let user = registered(h, &samples, "asha@example.com", None).await;
    send!(h, resetting, &user, &samples.code(0));
    let mut reset = resetting(h, &user).await;
    let hash = PasswordHash::from_stored("$argon2id$new".to_owned());
    let record = samples.code_record(1);
    reset.replace_password(&hash, &record).await.unwrap();
    let (sessions, session) = (h.sessions(), samples.session());
    let (id, compared, new) = (user.id, user.password_hash.clone(), session.clone());
    let login = tokio::spawn(async move { sessions.start(id, &compared, &new).await });
    sleep(h.lock_limit() / 4).await;
    assert!(!login.is_finished(), "it did not wait for the reset");
    let expected = if is_stored {
        reset.commit().await.unwrap();
        SessionStart::PasswordChanged
    } else {
        reset.rollback().await.unwrap();
        SessionStart::Started
    };
    assert_eq!(login.await.unwrap(), Ok(expected));
    let is_live = h.stored_session(session.id).await.is_some();
    assert_eq!(is_live, !is_stored);
}

pub async fn a_login_that_waited_for_a_reset_stores_nothing(h: &impl CodeHarness) {
    login_during_a_reset(h, true).await;
}

pub async fn a_login_that_waited_for_an_unfinished_reset_goes_on(h: &impl CodeHarness) {
    login_during_a_reset(h, false).await;
}
