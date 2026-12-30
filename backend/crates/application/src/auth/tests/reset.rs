use std::sync::Arc;

use domain::CodePurpose::{ResetPassword, VerifyEmail};
use domain::policy::BACKGROUND_PLACES;
use domain::{Password, SessionEndReason};

use super::codes::{ASHA, NEW, Setup, from, not, reset_request};
use super::{PASSWORD, settle};
use crate::ports::{Background as _, PasswordCheck, PasswordHasherError, UserReader as _};
use crate::test_support::fakes::{CommitFault, Point};
use crate::test_support::samples::at;
use crate::{FieldProblem, RequestField, ResetError, ResetEvent, ResetRequest};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const NOBODY: &str = "nobody@example.com";

impl Setup {
    /// Whether this is the password now.
    async fn is_password(&self, text: &str) -> bool {
        let stored = self.f.store.password_hash(self.first.user.id);
        let password = Password::enter(text).unwrap();
        let checked = self.f.passwords.verify(password, stored).await.unwrap();
        checked != PasswordCheck::Wrong
    }

    /// How many events of Asha this network has.
    fn of_network(&self, client: u8, event: ResetEvent) -> Option<usize> {
        self.limiter.resets(from(client), self.first.user.id, event)
    }
}

#[tokio::test(start_paused = true)]
async fn a_code_replaces_the_password_and_ends_every_session() {
    let s = Setup::new().await;
    s.f.register("ravi@example.com").await.unwrap();
    s.at(60);
    s.f.emails.take();
    // In whatever case it is written; the email goes to the address of the registration.
    s.resets
        .forgot(Some("ASHA@Example.com"), from(1), "req_forgot")
        .unwrap();
    settle().await;
    let code = s.emailed().unwrap();
    assert_eq!(s.count(ResetPassword), (1, 1));
    s.at(70);
    assert_eq!(s.reset(1, &code).await, Ok(()));
    assert!(s.is_password(NEW).await && !s.is_password(PASSWORD).await);
    let sessions = s.f.store.sessions();
    let ended = sessions.iter().filter(|session| session.end.is_some());
    let ended: Vec<_> = ended
        .map(|session| (session.user_id, session.end))
        .collect();
    let end = Some((SessionEndReason::PasswordReset, at(70)));
    assert_eq!(ended, [(s.first.user.id, end)]);
    assert_eq!(sessions.len(), 2);
    let stored = s.stored();
    let [(action, record)] = &stored.records[..] else {
        panic!("not exactly one entry");
    };
    assert_eq!(
        (action.as_str(), record.request_id.as_str()),
        ("PASSWORD_RESET", "req_reset")
    );
    // It is no proof of the address (M6-11), and touches no code for that.
    let user =
        s.f.store
            .find_profile(s.first.user.id)
            .await
            .unwrap()
            .unwrap();
    assert!(!user.is_email_verified);
    assert_eq!(s.count(VerifyEmail), (1, 1));

    // It works once.
    assert_eq!(s.reset(1, &code).await, Err(ResetError::WrongCode));
    assert_eq!(s.stored(), stored);
}

/// The answer exists before anything is looked up, so it cannot depend on it.
#[tokio::test(start_paused = true)]
async fn asking_for_a_code_reveals_nothing() {
    let s = Setup::new().await;
    s.at(60);
    for (email, emails) in [(ASHA, 1), (NOBODY, 0), (ASHA, 0)] {
        assert_eq!(s.resets.forgot(Some(email), from(1), "req_forgot"), Ok(()));
        assert_eq!(s.watched.take(), (0, 0, vec![]));
        assert_eq!(s.f.background.free(), BACKGROUND_PLACES - 1);
        settle().await;
        assert_eq!(s.watched.take(), (1, 0, vec![]));
        assert_eq!(s.f.emails.take().len(), emails, "{email}");
        assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
    }
    for (email, problem) in [
        (None, FieldProblem::Required),
        (Some("asha"), FieldProblem::Invalid),
    ] {
        let error = s.resets.forgot(email, from(1), "req_forgot");
        let Err(ResetError::Invalid(errors)) = error else {
            panic!("{error:?}");
        };
        assert_eq!(
            (errors[0].field, errors[0].problem),
            (RequestField::Email, problem)
        );
    }
    let _taken: Vec<_> = (0..BACKGROUND_PLACES)
        .map(|_| s.f.background.reserve("req_1").unwrap())
        .collect();
    let s2 = Setup::without_sender().await;
    for email in [ASHA, NOBODY] {
        let busy = s.resets.forgot(Some(email), from(1), "req_forgot");
        assert_eq!(busy, Err(ResetError::Unavailable));
        let off = s2.resets.forgot(Some(email), from(1), "req_forgot");
        assert_eq!(off, Err(ResetError::NoSender));
    }
    settle().await;
    assert_eq!(
        (s.watched.take(), s2.watched.take()),
        ((0, 0, vec![]), (0, 0, vec![]))
    );
}

/// The same answer and the same work, as far as a service can give it.
#[tokio::test(start_paused = true)]
async fn a_reset_for_an_unknown_address_looks_like_a_wrong_code() {
    let s = Setup::new().await;
    // Nobody has asked for a code.
    for email in [ASHA, NOBODY] {
        let request = reset_request(email, "123456");
        let error = s.resets.reset(request, from(1), "req_reset").await;
        assert_eq!(error, Err(ResetError::WrongCode));
        assert_eq!(s.watched.take(), (1, 1, vec![false]), "{email}");
        s.f.store.fail_operation_after(0);
        let error = s
            .resets
            .reset(reset_request(email, "123456"), from(1), "req_reset");
        assert_eq!(error.await, Err(ResetError::Unavailable));
        s.watched.take();
        for (planned, expected) in [
            (PasswordHasherError::Busy, ResetError::Unavailable),
            (PasswordHasherError::Failed, ResetError::Failed),
        ] {
            *s.watched.is_busy.lock().unwrap() = Some(planned);
            let error = s
                .resets
                .reset(reset_request(email, "123456"), from(1), "req_reset");
            assert_eq!(error.await, Err(expected));
            assert_eq!(s.watched.take(), (0, 1, vec![]), "{email}");
        }
    }
    assert_eq!(s.wrong(ResetPassword), 0);
    assert_eq!(s.of_network(1, ResetEvent::WrongCode), Some(0));
}

#[tokio::test(start_paused = true)]
async fn every_wrong_field_is_reported_at_once_and_no_code_is_used_up() {
    use FieldProblem::*;
    use RequestField::{Code, Email, NewPassword};
    let s = Setup::new().await;
    s.at(60);
    let code = s.forgot(1).await.unwrap();
    s.watched.take();
    let with = |password: &str| ResetRequest {
        new_password: Some(password.to_owned()),
        ..reset_request(ASHA, &code)
    };
    let wrong = ResetRequest {
        email: Some("asha".to_owned()),
        code: Some("12345".to_owned()),
        new_password: Some("short".to_owned()),
    };
    for (request, expected) in [
        (
            ResetRequest::default(),
            vec![(Email, Required), (Code, Required), (NewPassword, Required)],
        ),
        (
            wrong,
            vec![(Email, Invalid), (Code, Invalid), (NewPassword, TooShort)],
        ),
        (with(&"x".repeat(129)), vec![(NewPassword, TooLong)]),
        (with("passwordpassword"), vec![(NewPassword, TooCommon)]),
        (with(ASHA), vec![(NewPassword, TooCommon)]),
    ] {
        let error = s.resets.reset(request, from(1), "req_reset").await;
        let Err(ResetError::Invalid(errors)) = error else {
            panic!("{error:?}");
        };
        let found: Vec<_> = errors.iter().map(|e| (e.field, e.problem)).collect();
        assert_eq!(found, expected);
    }
    assert_eq!(s.watched.take(), (0, 0, vec![]));
    // While the hasher is busy, neither.
    *s.watched.is_busy.lock().unwrap() = Some(PasswordHasherError::Busy);
    assert_eq!(s.reset(1, &code).await, Err(ResetError::Unavailable));
    assert_eq!(s.reset(1, &code).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn whatever_is_wrong_with_a_code_the_answer_is_the_same() {
    let s = Setup::new().await;
    let refused = Err(ResetError::WrongCode);
    s.at(60);
    let first = s.forgot(1).await.unwrap();
    for (count, code) in [(1, not(&first)), (2, s.first_code.as_str())] {
        assert_eq!(s.reset(1, code).await, refused);
        assert_eq!(s.wrong(ResetPassword), count);
        assert_eq!(s.of_network(1, ResetEvent::WrongCode), Some(count));
    }
    s.at(120);
    let second = s.forgot(1).await.unwrap();
    assert_eq!(s.reset(1, &first).await, refused);
    s.at(120 + 10 * MINUTE);
    assert_eq!(s.reset(1, &second).await, refused);
    assert_eq!((s.wrong(ResetPassword), s.wrong(VerifyEmail)), (3, 0));
    s.at(119 + 10 * MINUTE);
    assert_eq!(s.reset(1, &second).await, Ok(()));
}

/// A failure at each step, with the right code and a wrong one.
#[tokio::test(start_paused = true)]
async fn a_failure_changes_nothing_and_never_says_whether_the_code_was_right() {
    let s = Setup::new().await;
    s.at(60);
    let code = s.forgot(1).await.unwrap();
    let before = s.stored();
    let counted = || s.of_network(1, ResetEvent::WrongCode);
    for code in [code.as_str(), not(&code)] {
        for failing in 0..2 {
            s.f.store.fail_operation_after(failing);
            assert_eq!(s.reset(1, code).await, Err(ResetError::Unavailable));
            assert_eq!((s.stored(), counted()), (before.clone(), Some(0)));
        }
    }
    s.f.store.lose_next_commit(CommitFault::LostBeforeStoring);
    assert_eq!(s.reset(1, &code).await, Err(ResetError::OutcomeUnknown));
    assert_eq!((s.stored(), counted()), (before.clone(), Some(0)));
    // An attempt whose outcome is unknown counts here, whether it was stored or not.
    for (fault, stored) in [
        (CommitFault::LostBeforeStoring, 0),
        (CommitFault::LostAfterStoring, 1),
    ] {
        s.f.store.lose_next_commit(fault);
        let error = s.reset(1, not(&code)).await;
        assert_eq!(error, Err(ResetError::OutcomeUnknown));
        assert_eq!(s.wrong(ResetPassword), stored);
    }
    assert_eq!(counted(), Some(2));
    s.f.store.lose_next_commit(CommitFault::LostAfterStoring);
    assert_eq!(s.reset(1, &code).await, Err(ResetError::OutcomeUnknown));
    // It was stored, so the new password works, and the code does not.
    assert!(s.is_password(NEW).await);
    assert_eq!(s.reset(1, &code).await, Err(ResetError::WrongCode));
}

/// Half of the day's emails, and silently. The rest is for the other networks.
#[tokio::test(start_paused = true)]
async fn one_network_gets_five_emails_a_day_for_a_user() {
    let s = Setup::new().await;
    let mut sent = 0;
    for round in 0..6 {
        s.at(HOUR + round * 30 * MINUTE);
        let code = s.forgot(1).await;
        sent += usize::from(code.is_some());
        assert_eq!(code.is_some(), round < 5, "{round}");
    }
    assert_eq!((sent, s.of_network(1, ResetEvent::Email)), (5, Some(5)));
    // One from the registration, five from there, four from elsewhere: ten.
    for round in 6..12 {
        s.at(HOUR + round * 30 * MINUTE);
        assert_eq!(s.forgot(2).await.is_some(), round < 10, "{round}");
    }
    assert_eq!(s.of_network(2, ResetEvent::Email), Some(4));
    // What the user's limit refused did not count for the network.
    s.at(DAY + HOUR - 1);
    assert!(s.forgot(1).await.is_none() && s.forgot(2).await.is_some());
    s.at(DAY + HOUR + 60);
    assert!(s.forgot(1).await.is_some());
}

/// Ten of twenty. Beyond that, not even the right code is compared, and nothing is counted.
#[tokio::test(start_paused = true)]
async fn one_network_gets_ten_wrong_codes_a_day_for_a_user() {
    let s = Setup::new().await;
    let refused = Err(ResetError::WrongCode);
    for round in 1..=2 {
        s.at(round * HOUR);
        let code = s.forgot(1).await.unwrap();
        for _ in 0..5 {
            assert_eq!(s.reset(1, not(&code)).await, refused);
        }
    }
    assert_eq!(s.of_network(1, ResetEvent::WrongCode), Some(10));
    s.at(3 * HOUR);
    let code = s.forgot(2).await.unwrap();
    s.watched.take();
    for code in [code.as_str(), not(&code)] {
        assert_eq!(s.reset(1, code).await, refused);
        assert_eq!(s.watched.take(), (1, 1, vec![false]));
    }
    assert_eq!(s.wrong(ResetPassword), 10);
    // Another network has the other half, and the right code works there.
    for _ in 0..4 {
        assert_eq!(s.reset(2, not(&code)).await, refused);
    }
    assert_eq!(s.wrong(ResetPassword), 14);
    assert_eq!(s.reset(2, &code).await, Ok(()));
}

/// The protection against being blocked is lost, the protection against guessing is not.
#[tokio::test(start_paused = true)]
async fn with_a_full_table_the_limits_of_the_user_still_hold() {
    let s = Setup::with_capacity(0).await;
    let refused = Err(ResetError::WrongCode);
    s.at(60);
    let code = s.forgot(1).await.unwrap();
    for _ in 0..6 {
        assert_eq!(s.reset(1, not(&code)).await, refused);
    }
    assert_eq!(s.reset(1, &code).await, refused);
    assert_eq!(s.wrong(ResetPassword), 5);
    // The third email of this hour is the last.
    s.at(120);
    assert!(s.forgot(1).await.is_some());
    s.at(180);
    assert!(s.forgot(1).await.is_none());
    assert_eq!(s.of_network(1, ResetEvent::Email), None);
    // From here on, only the limits of the day are left: 10 emails and 20 attempts.
    let (mut emails, mut wrong) = (3, 5);
    for round in 1..=20 {
        s.at(round * HOUR + 180);
        let Some(code) = s.forgot(1).await else {
            continue;
        };
        emails += 1;
        for _ in 0..6 {
            assert_eq!(s.reset(1, not(&code)).await, refused);
        }
        wrong = s.wrong(ResetPassword);
    }
    assert_eq!((emails, wrong), (10, 20));
}

/// Cases 6a to 6f and 7 of ADR-0010, also with both the request and the task. The answer never
/// depends on the task.
#[tokio::test(start_paused = true)]
async fn a_panic_at_any_point_follows_the_table() {
    let lost = Some(CommitFault::LostBeforeStoring);
    for (point, fault, is_stored, emails, counted) in [
        (Point::BeforeHandover, None, false, 0, 0),
        (Point::BeforePreparing, None, false, 0, 0),
        (Point::BeforeCommit, None, false, 0, 0),
        (Point::DuringCommit, lost, false, 0, 1),
        (Point::DuringCommit, None, true, 0, 1),
        (Point::AfterCommit, None, true, 0, 1),
        (Point::BeforeSending, None, true, 0, 1),
        (Point::Sending, None, true, 1, 1),
        (Point::AfterHandover, None, true, 1, 1),
    ] {
        for is_request_panicking in [false, true] {
            let s = Arc::new(Setup::new().await);
            s.at(60);
            let old = s.forgot(1).await.unwrap();
            s.at(120);
            s.f.steered.take_reached();
            s.f.steered.panic_at(point);
            if is_request_panicking {
                s.f.steered.panic_at(Point::AfterHandover);
            }
            if let Some(fault) = fault {
                s.f.store.lose_next_commit(fault);
            }
            let request = s.clone();
            let request =
                tokio::spawn(async move { request.resets.forgot(Some(ASHA), from(1), "req_1") });
            let is_answered = !is_request_panicking
                && !matches!(point, Point::BeforeHandover | Point::AfterHandover);
            assert_eq!(
                request.await.ok(),
                is_answered.then_some(Ok(())),
                "{point:?}"
            );
            settle().await;
            let codes = if is_stored { (2, 1) } else { (1, 1) };
            assert_eq!(s.count(ResetPassword), codes, "{point:?}");
            assert_eq!(
                s.of_network(1, ResetEvent::Email),
                Some(1 + counted),
                "{point:?}"
            );
            assert_eq!(s.f.background.free(), BACKGROUND_PLACES, "{point:?}");
            let reached = s.f.steered.take_reached();
            let runs = reached.iter().filter(|p| **p == Point::BeforePreparing);
            assert_eq!(runs.count(), usize::from(point != Point::BeforeHandover));
            let new = s.emailed();
            assert_eq!(new.is_some(), emails == 1, "{point:?}");

            // The new code works if there is one, and otherwise the old one.
            if is_stored {
                assert_eq!(s.reset(1, &old).await, Err(ResetError::WrongCode));
            } else {
                assert_eq!(s.reset(1, &old).await, Ok(()), "{point:?}");
            }
            if let Some(new) = new {
                assert_eq!(s.reset(1, &new).await, Ok(()));
            } else if is_stored {
                s.at(179);
                assert!(s.forgot(1).await.is_none());
                s.at(HOUR + 60);
                let next = s.forgot(1).await.unwrap();
                assert_eq!(s.reset(1, &next).await, Ok(()));
            }
        }
    }
}

/// The request has panicked, and the task goes on from before its first question.
#[tokio::test(start_paused = true)]
async fn after_a_panic_of_the_request_an_email_still_needs_a_confirmed_commit() {
    for (fault, is_stored, emails) in [
        (None, true, 1),
        (Some(CommitFault::LostBeforeStoring), false, 0),
        (Some(CommitFault::LostAfterStoring), true, 0),
    ] {
        for email in [ASHA, NOBODY] {
            let s = Arc::new(Setup::new().await);
            s.at(60);
            s.f.steered.hold_at(Point::BeforePreparing);
            s.f.steered.panic_at(Point::AfterHandover);
            let request = s.clone();
            let request =
                tokio::spawn(async move { request.resets.forgot(Some(email), from(1), "req_1") });
            assert!(request.await.unwrap_err().is_panic());
            settle().await;
            assert_eq!(s.watched.take(), (0, 0, vec![]));
            assert_eq!(s.f.background.free(), BACKGROUND_PLACES - 1);
            if let Some(fault) = fault {
                s.f.store.lose_next_commit(fault);
            }
            s.f.steered.release(Point::BeforePreparing);
            settle().await;
            assert_eq!(s.watched.take(), (1, 0, vec![]));
            let is_known = email == ASHA;
            let (codes, active) = s.count(ResetPassword);
            assert_eq!(
                (codes, active),
                if is_known && is_stored {
                    (1, 1)
                } else {
                    (0, 0)
                }
            );
            assert_eq!(s.f.emails.sent().len(), if is_known { emails } else { 0 });
            assert_eq!(s.f.background.free(), BACKGROUND_PLACES);
        }
    }
}

/// Counted before the commit, and taken back only while nothing can have been stored.
#[tokio::test(start_paused = true)]
async fn a_cancelled_reset_is_counted_exactly() {
    let s = Arc::new(Setup::new().await);
    s.at(60);
    s.f.steered.hold_at(Point::BeforeCommit);
    assert_eq!(s.resets.forgot(Some(ASHA), from(1), "req_1"), Ok(()));
    settle().await;
    assert_eq!(s.of_network(1, ResetEvent::Email), Some(1));
    // A reset that waits for the user, who is locked by the task above.
    let request = s.clone();
    let waiting = tokio::spawn(async move { request.reset(1, "123456").await });
    settle().await;
    waiting.abort();
    settle().await;
    s.f.steered.release(Point::BeforeCommit);
    settle().await;
    assert_eq!(s.of_network(1, ResetEvent::WrongCode), Some(0));
    let code = s.emailed().unwrap();
    assert_eq!(s.reset(1, &code).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn of_many_parallel_requests_each_limit_holds() {
    let s = Setup::new().await;
    s.at(60);
    for _ in 0..20 {
        assert_eq!(s.resets.forgot(Some(ASHA), from(1), "req_1"), Ok(()));
    }
    settle().await;
    let code = s.emailed().unwrap();
    assert_eq!(s.count(ResetPassword), (1, 1));
    assert_eq!(s.of_network(1, ResetEvent::Email), Some(1));
    let guesses = (0..4).map(|_| s.reset(1, not(&code)));
    futures_util::future::join_all(guesses).await;
    assert_eq!(s.wrong(ResetPassword), 4);
    let right = futures_util::future::join_all((0..20).map(|_| s.reset(1, &code))).await;
    assert_eq!(right.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(s.wrong(ResetPassword), 4);
}
