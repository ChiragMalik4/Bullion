//! The removal of old records. Who decides what is old is up to the adapter; the cases only say
//! how long ago everything was stored.

use std::sync::Arc;

use async_trait::async_trait;
use domain::policy::{
    CLEAN_UP_BATCH, CODE_LIFETIME, EXPIRED_CODES_KEPT, EXPIRED_SESSIONS_KEPT, USED_TOKENS_KEPT,
    WRONG_CODES_KEPT,
};
use domain::{AuditEntryId, RefreshTokenHash};
use time::{Duration, OffsetDateTime};
use tokio::time::Instant;

use super::codes::StoredCodes;
use super::deletion::{DeletionHarness, StoredEntry};
use super::sessions::StoredSession;
use crate::ports::{
    CleanUp, Deletion, DeletionOrder, NewAccount, NewSession, NewUser, OldRecords,
    RefreshUnitOfWork, Rotation, SessionEnding, SessionStart, SessionToEnd,
};
use crate::test_support::samples::{Samples, at};

#[async_trait]
pub trait CleanUpHarness: DeletionHarness {
    fn clean_up(&self) -> Arc<dyn CleanUp>;

    /// For everything that is stored now, this is the present. Can be called again, but only if
    /// nothing was stored since.
    async fn let_it_be(&self, now: OffsetDateTime);
}

const KINDS: [OldRecords; 4] = [
    OldRecords::UsedRefreshTokens,
    OldRecords::ExpiredSessions,
    OldRecords::EmailCodes,
    OldRecords::WrongEmailCodes,
];

/// The clock of a real storage goes on during a case.
const MINUTE: Duration = Duration::minutes(1);

/// Second 0: a code. 10: the second session refreshes. 20: a wrong attempt, and the third
/// session ends. All three sessions expire at 60.
struct Person {
    user: NewUser,
    account: NewAccount,
    unused: NewSession,
    refreshed: NewSession,
    next_token: RefreshTokenHash,
    ended: NewSession,
}

/// When each kind of a [`Person`] has been kept for long enough.
fn due(records: OldRecords) -> OffsetDateTime {
    match records {
        OldRecords::UsedRefreshTokens => at(10) + USED_TOKENS_KEPT,
        OldRecords::ExpiredSessions => at(60) + EXPIRED_SESSIONS_KEPT,
        OldRecords::EmailCodes => at(0) + CODE_LIFETIME + EXPIRED_CODES_KEPT,
        OldRecords::WrongEmailCodes => at(20) + WRONG_CODES_KEPT,
    }
}

async fn locked(h: &impl CleanUpHarness, token: &RefreshTokenHash) -> Box<dyn RefreshUnitOfWork> {
    h.sessions().lock_by_token(token).await.unwrap().unwrap()
}

async fn person(h: &impl CleanUpHarness, samples: &Samples, email: &str) -> Person {
    let user = samples.new_user(email);
    let account = NewAccount {
        user_id: user.id,
        ..samples.account()
    };
    let portfolio = samples.portfolio(account.id, 100_000);
    let mut tx = h.registration().begin().await.unwrap();
    let own = tx.new_user().insert_user(&user).await.unwrap();
    own.insert_code(&samples.code(0)).await.unwrap();
    let store = tx.new_account().insert_account(account).await.unwrap();
    store.portfolios().insert(&portfolio).await.unwrap();
    let credit = samples.initial_credit(&portfolio);
    store.ledger().append(&[credit]).await.unwrap();
    tx.commit().await.unwrap();

    let [unused, refreshed, ended] = [(); 3].map(|()| samples.session());
    for session in [&unused, &refreshed, &ended] {
        let started = h.sessions();
        let started = started.start(user.id, &user.password_hash, session).await;
        assert_eq!(started, Ok(SessionStart::Started));
    }
    let next = samples.session();
    let mut tx = locked(h, &refreshed.refresh_token_hash).await;
    let rotation = Rotation {
        token_id: next.refresh_token_id,
        token_hash: next.refresh_token_hash,
        issued_at: at(10),
        last_used_at: at(10),
        expires_at: at(60),
    };
    tx.rotate(&rotation).await.unwrap();
    tx.commit().await.unwrap();
    let record = samples.session_record(20);
    let ending = SessionToEnd::Own(ended.id);
    let done = h.sessions().end(user.id, ending, &record).await;
    assert_eq!(done, Ok(SessionEnding::Ended));
    let locked = h.verification().lock_for_verification(user.id).await;
    let mut tx = locked.unwrap().unwrap();
    tx.count_wrong(&samples.wrong_code(20)).await.unwrap();
    tx.commit().await.unwrap();
    Person {
        user,
        account,
        unused,
        refreshed,
        next_token: next.refresh_token_hash,
        ended,
    }
}

/// What a clean-up could touch.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    unused: Option<StoredSession>,
    refreshed: Option<StoredSession>,
    ended: Option<StoredSession>,
    codes: StoredCodes,
    entries: Vec<StoredEntry>,
}

/// The times are left out: the harness may have moved them.
async fn seen(h: &impl CleanUpHarness, person: &Person) -> Seen {
    let zero = OffsetDateTime::UNIX_EPOCH;
    let session = async |session: &NewSession| {
        let mut stored = h.stored_session(session.id).await?;
        stored.created_at = zero;
        stored.last_used_at = zero;
        stored.expires_at = zero;
        stored.end = stored.end.map(|(reason, _)| (reason, zero));
        for token in &mut stored.tokens {
            token.issued_at = zero;
            token.used_at = token.used_at.map(|_| zero);
        }
        Some(stored)
    };
    let mut codes = h.stored_codes(person.user.id).await.unwrap();
    for code in &mut codes.codes {
        code.created_at = zero;
    }
    for (_, wrong) in &mut codes.wrong {
        wrong.attempted_at = zero;
    }
    Seen {
        unused: session(&person.unused).await,
        refreshed: session(&person.refreshed).await,
        ended: session(&person.ended).await,
        codes,
        entries: h.stored_entries().await,
    }
}

async fn remove(h: &impl CleanUpHarness, records: OldRecords) -> usize {
    h.clean_up().remove_batch(records).await.unwrap()
}

/// Takes from what was seen before what this kind removes.
fn without(mut seen: Seen, records: OldRecords) -> Seen {
    match records {
        OldRecords::UsedRefreshTokens => {
            let refreshed = seen.refreshed.as_mut().unwrap();
            refreshed.tokens.retain(|token| token.used_at.is_none());
        }
        OldRecords::ExpiredSessions => {
            (seen.unused, seen.ended) = (None, None);
            for entry in &mut seen.entries {
                entry.session_id = None;
            }
        }
        OldRecords::EmailCodes => seen.codes.codes.clear(),
        OldRecords::WrongEmailCodes => seen.codes.wrong.clear(),
    }
    seen
}

pub async fn each_kind_removes_its_own_old_records(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(at(0) + USED_TOKENS_KEPT * 2).await;
    let mut expected = seen(h, &person).await;
    // Sessions first here, because the used token must protect one of them.
    for (records, count) in [
        (OldRecords::ExpiredSessions, 2),
        (OldRecords::UsedRefreshTokens, 1),
        (OldRecords::WrongEmailCodes, 1),
        (OldRecords::EmailCodes, 1),
    ] {
        assert_eq!(remove(h, records).await, count, "{records:?}");
        expected = without(expected, records);
        assert_eq!(seen(h, &person).await, expected, "{records:?}");
    }
}

/// An adapter tests the exact moment with its own clock.
pub async fn what_is_not_old_enough_stays(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let mut expected = seen(h, &person).await;
    let mut kinds = KINDS;
    kinds.sort_by_key(|records| due(*records));
    for records in kinds {
        h.let_it_be(due(records) - MINUTE).await;
        assert_eq!(remove(h, records).await, 0, "{records:?}");
        assert_eq!(seen(h, &person).await, expected, "{records:?}");
        h.let_it_be(due(records) + MINUTE).await;
        let count = if records == OldRecords::ExpiredSessions {
            2
        } else {
            1
        };
        assert_eq!(remove(h, records).await, count, "{records:?}");
        expected = without(expected, records);
        assert_eq!(seen(h, &person).await, expected, "{records:?}");
    }
}

pub async fn a_session_waits_for_its_used_tokens(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(at(0) + USED_TOKENS_KEPT * 2).await;
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 2);
    assert!(seen(h, &person).await.refreshed.is_some());
    assert_eq!(remove(h, OldRecords::UsedRefreshTokens).await, 1);
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 1);
    assert_eq!(h.stored_session(person.refreshed.id).await, None);
    // Together with its last token.
    let found = h.sessions().lock_by_token(&person.next_token).await;
    assert!(found.unwrap().is_none());
}

pub async fn the_entry_of_a_removed_session_stays_with_its_user(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(due(OldRecords::ExpiredSessions) + MINUTE).await;
    let before = h.stored_entries().await;
    let [entry] = &before[..] else {
        panic!("not exactly one entry: {before:?}");
    };
    assert_eq!(entry.user_id, Some(person.user.id));
    assert_eq!(entry.session_id, Some(person.ended.id));
    assert!(entry.request_id.is_some());
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 2);
    let expected = StoredEntry {
        session_id: None,
        ..entry.clone()
    };
    assert_eq!(h.stored_entries().await, [expected]);
}

pub async fn a_user_can_be_deleted_after_a_clean_up(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(due(OldRecords::ExpiredSessions) + MINUTE).await;
    let before = h.stored_entries().await;
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 2);
    let session = samples.session();
    let started = h.sessions();
    let started = started.start(person.user.id, &person.user.password_hash, &session);
    assert_eq!(started.await, Ok(SessionStart::Started));
    let order = DeletionOrder {
        user_id: person.user.id,
        session_id: session.id,
        compared: &person.user.password_hash,
        entry_id: samples.id(AuditEntryId::from_uuid),
        now: at(30),
    };
    assert_eq!(h.deletion().delete(&order).await, Ok(Deletion::Deleted));
    let persistence = h.persistence();
    let account = persistence.begin_for_management(person.account.id).await;
    assert!(account.is_err());
    // The old one exactly once and without the user, and that of the deletion.
    let mut after = h.stored_entries().await;
    after.retain(|entry| entry.id != order.entry_id);
    let expected: Vec<_> = before.into_iter().map(StoredEntry::without_user).collect();
    assert_eq!(after, expected);
}

pub async fn a_batch_is_limited_and_begins_with_the_oldest(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    let locked = h.verification().lock_for_verification(person.user.id).await;
    let mut tx = locked.unwrap().unwrap();
    // With the one that is there, one more than a batch.
    for second in 0..i64::try_from(CLEAN_UP_BATCH).unwrap() {
        let attempt = samples.wrong_code(20 - 1 - second);
        tx.count_wrong(&attempt).await.unwrap();
    }
    tx.commit().await.unwrap();
    let before = seen(h, &person).await;
    let (_, youngest) = before.codes.wrong[0];
    h.let_it_be(due(OldRecords::WrongEmailCodes) + MINUTE).await;
    assert_eq!(remove(h, OldRecords::WrongEmailCodes).await, CLEAN_UP_BATCH);
    let after = seen(h, &person).await;
    let left: Vec<_> = after.codes.wrong.iter().map(|(_, w)| w.id).collect();
    assert_eq!(left, [youngest.id]);
    assert_eq!(remove(h, OldRecords::WrongEmailCodes).await, 1);
    assert_eq!(remove(h, OldRecords::WrongEmailCodes).await, 0);
}

pub async fn a_locked_session_is_left_without_waiting(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(due(OldRecords::ExpiredSessions) + MINUTE).await;
    let holder = locked(h, &person.unused.refresh_token_hash).await;
    let start = Instant::now();
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 1);
    assert!(start.elapsed() < h.lock_limit(), "it waited");
    assert!(h.stored_session(person.unused.id).await.is_some());
    holder.rollback().await.unwrap();
    assert_eq!(remove(h, OldRecords::ExpiredSessions).await, 1);
    assert_eq!(h.stored_session(person.unused.id).await, None);
}

pub async fn without_old_records_nothing_changes(h: &impl CleanUpHarness) {
    let samples = Samples::default();
    for records in KINDS {
        assert_eq!(remove(h, records).await, 0, "{records:?}");
    }
    let person = person(h, &samples, "asha@example.com").await;
    h.let_it_be(at(60)).await;
    let before = seen(h, &person).await;
    for records in KINDS {
        assert_eq!(remove(h, records).await, 0, "{records:?}");
    }
    assert_eq!(seen(h, &person).await, before);
}
