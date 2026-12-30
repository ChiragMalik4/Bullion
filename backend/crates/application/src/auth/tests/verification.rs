use std::sync::Arc;
use std::time::Duration;

use domain::CodePurpose::{ResetPassword, VerifyEmail};
use domain::UserId;
use domain::policy::BACKGROUND_PLACES;

use super::codes::{Setup, not};
use super::settle;
use crate::ports::{Background as _, UserReader as _};
use crate::test_support::fakes::{CommitFault, Point};
use crate::test_support::samples::at;
use crate::{Caller, FieldProblem, RequestField, TooMany, VerificationError};

const TEN_MINUTES: i64 = 10 * 60;
const QUARTER: i64 = 15 * 60;

impl Setup {
    async fn verify(&self, code: &str) -> Result<bool, VerificationError> {
        let user = self
            .verification
            .verify(self.caller, Some(code), "req_verify");
        Ok(user.await?.is_email_verified)
    }

    async fn resend(&self) -> Result<time::OffsetDateTime, VerificationError> {
        self.verification.resend(self.caller, "req_resend").await
    }

    async fn is_verified(&self) -> bool {
        let profile = self.f.store.find_profile(self.first.user.id).await;
        profile.unwrap().unwrap().is_email_verified
    }
}

fn too_soon(seconds: u64) -> VerificationError {
    VerificationError::TooSoon(TooMany {
        retry_after: Duration::from_secs(seconds),
    })
}

#[tokio::test(start_paused = true)]
async fn the_code_of_the_registration_verifies_the_address() {
    let s = Setup::new().await;
    s.at(5);
    let user = s
        .verification
        .verify(s.caller, Some(&s.first_code), "req_verify");
    let user = user.await.unwrap();
    assert!(user.is_email_verified && s.is_verified().await);
    assert_eq!((user.id, &user.name), (s.first.user.id, &s.first.user.name));
    let stored = s.stored();
    assert_eq!(stored.verified_at, Some(at(5)));
    let [(action, record)] = &stored.records[..] else {
        panic!("not exactly one entry");
    };
    assert_eq!(action, "EMAIL_VERIFIED");
    assert_eq!(
        (record.request_id.as_str(), record.created_at),
        ("req_verify", at(5))
    );
    // The user stays signed in.
    assert!(
        s.f.store
            .session(s.caller.session_id)
            .unwrap()
            .end
            .is_none()
    );

    // Whatever comes now, the answer is the same, and nothing happens.
    for code in [s.first_code.as_str(), not(&s.first_code)] {
        assert_eq!(s.verify(code).await, Ok(true));
    }
    assert_eq!(s.stored(), stored);
}

#[tokio::test(start_paused = true)]
async fn a_malformed_code_is_not_an_attempt() {
    use FieldProblem::{Invalid, Required};
    let s = Setup::new().await;
    for (code, problem) in [
        (None, Required),
        (Some(""), Invalid),
        (Some("12345"), Invalid),
        (Some("1234567"), Invalid),
        (Some(" 12345"), Invalid),
        (Some("12345a"), Invalid),
        (Some("１２３４５６"), Invalid),
    ] {
        let error = s.verification.verify(s.caller, code, "req_verify").await;
        let Err(VerificationError::Invalid(errors)) = error else {
            panic!("{error:?}");
        };
        let found: Vec<_> = errors.iter().map(|e| (e.field, e.problem)).collect();
        assert_eq!(found, [(RequestField::Code, problem)]);
    }
    assert_eq!(s.watched.take(), (0, 0, vec![]));
}

/// Only what was compared is counted.
#[tokio::test(start_paused = true)]
async fn whatever_is_wrong_with_a_code_the_answer_is_the_same() {
    let s = Setup::new().await;
    let refused = Err(VerificationError::WrongCode);
    assert_eq!(s.verify(not(&s.first_code)).await, refused);
    assert_eq!(s.wrong(VerifyEmail), 1);
    // For the other purpose.
    s.at(60);
    let reset = s.forgot(1).await.unwrap();
    assert_eq!(s.verify(&reset).await, refused);
    assert_eq!((s.wrong(VerifyEmail), s.wrong(ResetPassword)), (2, 0));
    // Replaced.
    s.at(120);
    s.resend().await.unwrap();
    settle().await;
    let second = s.emailed().unwrap();
    assert_eq!(s.verify(&s.first_code).await, refused);
    assert_eq!(s.wrong(VerifyEmail), 3);
    s.watched.take();
    // Too old. Compared with nothing, and not counted.
    s.at(120 + TEN_MINUTES);
    assert_eq!(s.verify(&second).await, refused);
    assert_eq!(s.watched.take(), (1, 0, vec![false]));
    assert_eq!(s.wrong(VerifyEmail), 3);
    assert!(!s.is_verified().await);
    // Just before that, it was right.
    s.at(119 + TEN_MINUTES);
    assert_eq!(s.verify(&second).await, Ok(true));
}

#[tokio::test(start_paused = true)]
async fn five_wrong_codes_stop_the_right_one_and_another_code_does_not_help() {
    let s = Setup::new().await;
    let refused = Err(VerificationError::WrongCode);
    for _ in 0..4 {
        assert_eq!(s.verify(not(&s.first_code)).await, refused);
    }
    s.at(60);
    s.resend().await.unwrap();
    settle().await;
    let second = s.emailed().unwrap();
    assert_eq!(s.verify(not(&second)).await, refused);
    s.watched.take();
    for _ in 0..3 {
        assert_eq!(s.verify(&second).await, refused);
        assert_eq!(s.watched.take(), (1, 0, vec![false]));
    }
    assert_eq!(s.wrong(VerifyEmail), 5);
    // A reset has its own attempts.
    s.at(120);
    let reset = s.forgot(1).await.unwrap();
    assert_eq!(s.reset(1, &reset).await, Ok(()));

    s.at(QUARTER - 1);
    s.f.emails.take();
    assert_eq!(s.verify(&second).await, refused);
    s.at(3_600);
    s.resend().await.unwrap();
    settle().await;
    let third = s.emailed().unwrap();
    assert_eq!(s.verify(&third).await, Ok(true));
}

/// The limits belong to the address, whatever the emails are for.
#[tokio::test(start_paused = true)]
async fn another_code_can_be_requested_when_the_limits_allow_it() {
    let s = Setup::new().await;
    assert_eq!(s.resend().await, Err(too_soon(60)));
    s.at(59);
    assert_eq!(s.resend().await, Err(too_soon(1)));
    assert_eq!(s.count(VerifyEmail), (1, 1));
    s.at(60);
    assert_eq!(s.resend().await, Ok(at(120)));
    assert_eq!(s.count(VerifyEmail), (2, 1));
    settle().await;
    s.emailed().unwrap();
    s.at(120);
    s.forgot(1).await.unwrap();
    // Three in an hour.
    s.at(180);
    assert_eq!(s.resend().await, Err(too_soon(3_600 - 180)));
    s.at(3_600);
    // The next one is possible when the second email is an hour old.
    assert_eq!(s.resend().await, Ok(at(3_660)));
    settle().await;
    assert!(s.emailed().is_some());
    assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
}

/// Everything above the line of the plan, in its order.
#[tokio::test(start_paused = true)]
async fn what_the_settings_and_the_load_decide_comes_before_the_database() {
    let s = Setup::without_sender().await;
    let nobody = Caller {
        user_id: UserId::from_uuid(uuid::Uuid::nil()),
        ..s.caller
    };
    // Also without a database, for nobody and for a verified user.
    s.f.store.fail_operation_after(0);
    for caller in [s.caller, nobody] {
        let error = s.verification.resend(caller, "req_resend").await;
        assert_eq!(error, Err(VerificationError::NoSender));
    }
    assert_eq!(s.watched.take(), (0, 0, vec![]));
    assert_eq!(
        s.verify(&s.first_code).await,
        Err(VerificationError::Unavailable)
    );
    assert_eq!(s.verify(&s.first_code).await, Ok(true));
    s.watched.take();
    assert_eq!(s.resend().await, Err(VerificationError::NoSender));
    assert_eq!(s.watched.take(), (0, 0, vec![]));

    let s = Setup::new().await;
    let taken: Vec<_> = (0..BACKGROUND_PLACES)
        .map(|_| s.f.background.reserve("req_1").unwrap())
        .collect();
    s.at(60);
    assert_eq!(s.resend().await, Err(VerificationError::Unavailable));
    assert_eq!(s.watched.take(), (0, 0, vec![]));
    assert_eq!(s.count(VerifyEmail), (1, 1));
    drop(taken);

    let error = s.verification.resend(nobody, "req_resend").await;
    assert_eq!(error, Err(VerificationError::UnknownUser));
    let error = s
        .verification
        .verify(nobody, Some("123456"), "req_verify")
        .await;
    assert_eq!(error, Err(VerificationError::UnknownUser));
    // Verified comes before too soon.
    assert_eq!(s.verify(&s.first_code).await, Ok(true));
    s.at(0);
    assert_eq!(s.resend().await, Err(VerificationError::AlreadyVerified));
    settle().await;
    assert!(s.f.emails.sent().is_empty());
    assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
}

/// Right and wrong codes get the same answer when something fails.
#[tokio::test(start_paused = true)]
async fn a_failure_changes_nothing_and_never_says_whether_the_code_was_right() {
    let s = Setup::new().await;
    let before = s.stored();
    for code in [s.first_code.as_str(), not(&s.first_code)] {
        for failing in 0..2 {
            s.f.store.fail_operation_after(failing);
            assert_eq!(s.verify(code).await, Err(VerificationError::Unavailable));
            assert_eq!(s.stored(), before);
        }
        s.f.store.lose_next_commit(CommitFault::LostBeforeStoring);
        assert_eq!(s.verify(code).await, Err(VerificationError::OutcomeUnknown));
        assert_eq!(s.stored(), before);
    }
    s.f.store.lose_next_commit(CommitFault::LostAfterStoring);
    let error = s.verify(not(&s.first_code)).await;
    assert_eq!(error, Err(VerificationError::OutcomeUnknown));
    assert_eq!(s.wrong(VerifyEmail), 1);
    s.f.store.lose_next_commit(CommitFault::LostAfterStoring);
    let error = s.verify(&s.first_code).await;
    assert_eq!(error, Err(VerificationError::OutcomeUnknown));
    // Repeating it shows what happened.
    assert_eq!(s.verify(&s.first_code).await, Ok(true));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_is_not_stored_for_certain_is_not_sent() {
    let s = Setup::new().await;
    s.at(60);
    for failing in 0..2 {
        s.f.store.fail_operation_after(failing);
        assert_eq!(s.resend().await, Err(VerificationError::Unavailable));
        assert_eq!(s.count(VerifyEmail), (1, 1));
    }
    s.f.store.lose_next_commit(CommitFault::LostBeforeStoring);
    assert_eq!(s.resend().await, Err(VerificationError::OutcomeUnknown));
    // The old one still works, and nothing counted.
    assert_eq!(s.count(VerifyEmail), (1, 1));
    s.f.store.lose_next_commit(CommitFault::LostAfterStoring);
    assert_eq!(s.resend().await, Err(VerificationError::OutcomeUnknown));
    assert_eq!(s.count(VerifyEmail), (2, 1));
    assert_eq!(s.resend().await, Err(too_soon(60)));
    assert_eq!(
        s.verify(&s.first_code).await,
        Err(VerificationError::WrongCode)
    );
    settle().await;
    assert!(s.f.emails.sent().is_empty());
    assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
}

/// An email that could not be delivered counts all the same, and nobody tries it again.
#[tokio::test(start_paused = true)]
async fn a_lost_email_leaves_a_code_that_can_be_replaced() {
    let s = Setup::new().await;
    s.at(60);
    s.f.emails.set_broken(true);
    s.resend().await.unwrap();
    settle().await;
    s.f.emails.set_broken(false);
    assert_eq!(s.f.emails.take_refused(), 1);
    assert_eq!(s.count(VerifyEmail), (2, 1));
    assert_eq!(
        s.verify(&s.first_code).await,
        Err(VerificationError::WrongCode)
    );
    s.at(119);
    assert_eq!(s.resend().await, Err(too_soon(1)));
    s.at(120);
    s.resend().await.unwrap();
    settle().await;
    let code = s.emailed().unwrap();
    assert_eq!(s.verify(&code).await, Ok(true));
}

/// Cases 6a to 6f and 7 of ADR-0010, also with both the request and the task.
#[tokio::test(start_paused = true)]
async fn a_panic_at_any_point_follows_the_table() {
    let unknown = || Some(Some(VerificationError::OutcomeUnknown));
    for (point, fault, answer, is_stored, emails) in [
        (Point::BeforeHandover, None, None, false, 0),
        (Point::BeforeCommit, None, unknown(), false, 0),
        (
            Point::DuringCommit,
            Some(CommitFault::LostBeforeStoring),
            unknown(),
            false,
            0,
        ),
        (Point::DuringCommit, None, unknown(), true, 0),
        (Point::AfterCommit, None, unknown(), true, 0),
        (Point::BeforeSending, None, Some(None), true, 0),
        (Point::Sending, None, Some(None), true, 1),
        (Point::AfterHandover, None, None, true, 1),
    ] {
        for is_request_panicking in [false, true] {
            let s = Arc::new(Setup::new().await);
            s.at(60);
            s.f.steered.panic_at(point);
            let mut answer = answer.clone();
            if is_request_panicking {
                s.f.steered.panic_at(Point::AfterHandover);
                answer = None;
            }
            if let Some(fault) = fault {
                s.f.store.lose_next_commit(fault);
            }
            let request = s.clone();
            let request = tokio::spawn(async move { request.resend().await.err() });
            assert_eq!(request.await.ok(), answer, "{point:?}");
            settle().await;
            let codes = if is_stored { (2, 1) } else { (1, 1) };
            assert_eq!(s.count(VerifyEmail), codes, "{point:?}");
            assert_eq!(s.f.emails.sent().len(), emails, "{point:?}");
            assert_eq!(s.f.background.free(), BACKGROUND_PLACES, "{point:?}");
            let reached = s.f.steered.take_reached();
            let runs = reached.iter().filter(|p| **p == Point::BeforeCommit);
            assert_eq!(runs.count(), usize::from(point != Point::BeforeHandover));

            // The old code works exactly if there is no new one.
            let is_right = s.verify(&s.first_code).await;
            assert_eq!(is_right.is_ok(), !is_stored, "{point:?}");
            if is_stored {
                assert_eq!(s.resend().await, Err(too_soon(60)));
                s.at(120);
                s.f.emails.take();
                s.resend().await.unwrap();
                settle().await;
                let code = s.emailed().unwrap();
                assert_eq!(s.verify(&code).await, Ok(true));
            }
        }
    }
}

/// Cases 1, 3 and 4 of ADR-0010, and a panic after the client has left.
#[tokio::test(start_paused = true)]
async fn a_client_that_leaves_changes_nothing_after_the_handover() {
    let start = |s: &Arc<Setup>| {
        let s = s.clone();
        tokio::spawn(async move { s.resend().await })
    };
    for (held, fault, panics, is_stored, emails) in [
        (Point::BeforeCommit, None, None, true, 1),
        (Point::DuringCommit, None, None, true, 1),
        (Point::AfterCommit, None, None, true, 1),
        (
            Point::BeforeCommit,
            Some(CommitFault::LostAfterStoring),
            None,
            true,
            0,
        ),
        (
            Point::BeforeCommit,
            Some(CommitFault::LostBeforeStoring),
            None,
            false,
            0,
        ),
        (
            Point::BeforeSending,
            None,
            Some(Point::BeforeSending),
            true,
            0,
        ),
    ] {
        let s = Arc::new(Setup::new().await);
        s.at(60);
        s.f.steered.hold_at(held);
        if let Some(fault) = fault {
            s.f.store.lose_next_commit(fault);
        }
        if let Some(point) = panics {
            s.f.steered.panic_at(point);
        }
        let request = start(&s);
        settle().await;
        request.abort();
        let _ = request.await;
        assert!(s.f.steered.has_reached(held));
        assert_eq!(s.f.background.free(), BACKGROUND_PLACES - 1);
        s.f.steered.release(held);
        settle().await;
        let codes = if is_stored { (2, 1) } else { (1, 1) };
        assert_eq!(s.count(VerifyEmail), codes, "{held:?}");
        assert_eq!(s.f.emails.sent().len(), emails, "{held:?}");
        assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
    }

    // While it waits for the user, the request still owns everything.
    let s = Arc::new(Setup::new().await);
    s.at(60);
    s.f.steered.hold_at(Point::BeforeCommit);
    let first = start(&s);
    settle().await;
    let second = start(&s);
    settle().await;
    assert_eq!(s.f.background.free(), BACKGROUND_PLACES - 2);
    second.abort();
    settle().await;
    assert_eq!(s.f.background.free(), BACKGROUND_PLACES - 1);
    s.f.steered.release(Point::BeforeCommit);
    assert_eq!(first.await.unwrap(), Ok(at(120)));
    settle().await;
    assert_eq!(s.count(VerifyEmail), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn of_many_parallel_requests_each_limit_holds() {
    let s = Setup::new().await;
    let guess = || s.verify(not(&s.first_code));
    let guesses = futures_util::future::join_all((0..20).map(|_| guess())).await;
    assert!(
        guesses
            .iter()
            .all(|g| *g == Err(VerificationError::WrongCode))
    );
    assert_eq!(s.wrong(VerifyEmail), 5);
    s.at(60);
    let sent = futures_util::future::join_all((0..20).map(|_| s.resend())).await;
    assert_eq!(sent.iter().filter(|sent| sent.is_ok()).count(), 1);
    assert_eq!(s.count(VerifyEmail), (2, 1));
}
