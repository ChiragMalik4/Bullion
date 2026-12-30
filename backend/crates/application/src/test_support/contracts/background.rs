//! Tasks that outlive their request. The cases need a runtime with one thread whose time is
//! paused, so that they can wait for a limit of ten seconds.

use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::policy::{BACKGROUND_AT_ONCE, BACKGROUND_PLACES, EMAIL_SENDING_LIMIT};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep};

use crate::ports::{Background, BackgroundPlace, CommitError, Delivery, EmailSenderError, Work};

/// What the parts of a task did, in their order.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<&'static str>>>);

impl Notes {
    fn add(&self, note: &'static str) {
        self.0.lock().unwrap().push(note);
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    /// Writes `begin`, waits until `gate` lets it through, and ends as planned.
    fn part<T: Send + 'static>(
        &self,
        begin: &'static str,
        gate: &Arc<Semaphore>,
        end: impl FnOnce() -> T + Send + 'static,
    ) -> Work<T> {
        let (notes, gate) = (self.clone(), gate.clone());
        Box::pin(async move {
            notes.add(begin);
            gate.acquire().await.unwrap().forget();
            end()
        })
    }
}

type Commit = fn() -> Result<(), CommitError>;
type Email = fn() -> Result<(), EmailSenderError>;

fn open() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(Semaphore::MAX_PERMITS >> 1))
}

fn closed() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(0))
}

fn delivery(notes: &Notes, commit: Commit, email: Email) -> Delivery {
    Delivery {
        commit: notes.part("commit", &open(), commit),
        email: notes.part("email", &open(), email),
    }
}

fn place(background: &dyn Background) -> Box<dyn BackgroundPlace> {
    background.reserve("req_test").expect("no free place")
}

/// Until every task that can go on has done so. Shorter than every limit.
async fn settle() {
    sleep(Duration::from_millis(10)).await;
}

/// Every place can be taken, and no more.
async fn assert_all_are_free(background: &dyn Background) {
    let taken: Vec<_> = (0..BACKGROUND_PLACES).map(|_| place(background)).collect();
    assert!(background.reserve("req_test").is_none(), "one too many");
    drop(taken);
}

const STORED: Commit = || Ok(());
const SENT: Email = || Ok(());

/// Both parts of a task, what may happen of it, and what the request learns.
type Ending = (
    Commit,
    Email,
    &'static [&'static str],
    Result<(), CommitError>,
);

/// Every way in which a task can end, with what it may still do.
const ENDINGS: [Ending; 7] = [
    (STORED, SENT, &["commit", "email"], Ok(())),
    (
        STORED,
        || Err(EmailSenderError),
        &["commit", "email"],
        Ok(()),
    ),
    (
        STORED,
        || panic!("while sending"),
        &["commit", "email"],
        Ok(()),
    ),
    (
        || Err(CommitError::RolledBack),
        SENT,
        &["commit"],
        Err(CommitError::RolledBack),
    ),
    (
        || Err(CommitError::OutcomeUnknown),
        SENT,
        &["commit"],
        Err(CommitError::OutcomeUnknown),
    ),
    (
        || panic!("while committing"),
        SENT,
        &["commit"],
        Err(CommitError::OutcomeUnknown),
    ),
    // The last one, so that the background still works after a panic.
    (STORED, SENT, &["commit", "email"], Ok(())),
];

pub async fn an_email_follows_only_a_confirmed_commit(background: &dyn Background) {
    let notes = Notes::default();
    for (commit, email, steps, result) in ENDINGS {
        let place = place(background);
        let reported = place.deliver(delivery(&notes, commit, email)).await;
        assert_eq!(reported, result);
        settle().await;
        assert_eq!(notes.take(), steps);
        assert_all_are_free(background).await;
    }
}

pub async fn work_without_a_result_follows_the_same_rule(background: &dyn Background) {
    let notes = Notes::default();
    for (commit, email, steps, _) in ENDINGS {
        let work = delivery(&notes, commit, email);
        let prepare = notes.part("prepare", &open(), || Some(work));
        place(background).prepare_and_deliver(prepare);
        // It did not run before this.
        assert_eq!(notes.take(), [""; 0]);
        settle().await;
        assert_eq!(notes.take(), [&["prepare"], steps].concat());
        assert_all_are_free(background).await;
    }
    let ends: [fn() -> Option<Delivery>; 2] = [|| None, || panic!("while preparing")];
    for end in ends {
        place(background).prepare_and_deliver(notes.part("prepare", &open(), end));
        settle().await;
        assert_eq!(notes.take(), ["prepare"]);
        assert_all_are_free(background).await;
    }
}

pub async fn a_place_that_is_not_used_is_free_again(background: &dyn Background) {
    let mut taken: Vec<_> = (0..BACKGROUND_PLACES).map(|_| place(background)).collect();
    for _ in 0..3 {
        assert!(background.reserve("req_test").is_none());
        drop(taken.pop());
        taken.push(place(background));
    }
    drop(taken);
    assert_all_are_free(background).await;
}

/// Nobody may have to wait for the answer for the task to finish.
pub async fn a_task_goes_on_when_nobody_waits_for_it(background: &dyn Background) {
    let notes = Notes::default();
    // Handed over by the call itself, and never looked at.
    drop(place(background).deliver(delivery(&notes, STORED, SENT)));
    settle().await;
    assert_eq!(notes.take(), ["commit", "email"]);

    // The request leaves during the commit.
    for (commit, steps) in [
        (STORED, &["email"][..]),
        (|| Err(CommitError::RolledBack), &[]),
        (|| Err(CommitError::OutcomeUnknown), &[]),
    ] {
        let gate = closed();
        let result = place(background).deliver(Delivery {
            commit: notes.part("commit", &gate, commit),
            email: notes.part("email", &open(), SENT),
        });
        let request = tokio::spawn(result);
        settle().await;
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert_eq!(notes.take(), ["commit"]);
        gate.add_permits(1);
        settle().await;
        assert_eq!(notes.take(), steps);
        assert_all_are_free(background).await;
    }
}

/// Emails wait for their turn, commits and their results never do.
pub async fn a_commit_never_waits_for_an_email(background: &dyn Background) {
    let (notes, gate) = (Notes::default(), closed());
    let more = 3;
    for _ in 0..BACKGROUND_AT_ONCE + more {
        let result = place(background).deliver(Delivery {
            commit: notes.part("commit", &open(), STORED),
            email: notes.part("email", &gate, SENT),
        });
        let started = Instant::now();
        assert_eq!(result.await, Ok(()));
        assert_eq!(started.elapsed(), Duration::ZERO);
    }
    settle().await;
    let count = |notes: &[&str], wanted| notes.iter().filter(|note| **note == wanted).count();
    let seen = notes.take();
    assert_eq!(count(&seen, "commit"), BACKGROUND_AT_ONCE + more);
    assert_eq!(count(&seen, "email"), BACKGROUND_AT_ONCE);
    // Each one that ends lets another one begin.
    gate.add_permits(1);
    settle().await;
    assert_eq!(notes.take(), ["email"]);
    gate.add_permits(BACKGROUND_AT_ONCE + more);
    settle().await;
    assert_eq!(notes.take(), ["email"; 2]);
    assert_all_are_free(background).await;
}

/// Preparing takes a turn as well, and keeps it until the email is sent.
pub async fn preparing_and_sending_share_the_turns(background: &dyn Background) {
    let (notes, gate) = (Notes::default(), closed());
    for _ in 0..=BACKGROUND_AT_ONCE {
        let work = Delivery {
            commit: notes.part("commit", &open(), STORED),
            email: notes.part("email", &gate, SENT),
        };
        let prepare = notes.part("prepare", &open(), || Some(work));
        place(background).prepare_and_deliver(prepare);
    }
    let result = place(background)
        .deliver(delivery(&notes, STORED, SENT))
        .await;
    assert_eq!(result, Ok(()));
    settle().await;
    let seen = notes.take();
    let count = |wanted| seen.iter().filter(|note| **note == wanted).count();
    assert_eq!(count("prepare"), BACKGROUND_AT_ONCE);
    assert_eq!(count("email"), BACKGROUND_AT_ONCE);
    gate.add_permits(BACKGROUND_AT_ONCE + 1);
    settle().await;
    let rest = notes.take();
    assert_eq!(rest.len(), 4, "{rest:?}");
    assert_all_are_free(background).await;
}

pub async fn sending_has_a_limit_and_is_not_repeated(background: &dyn Background) {
    let notes = Notes::default();
    let limit = EMAIL_SENDING_LIMIT.unsigned_abs();
    for is_prepared in [false, true] {
        let forever = notes.clone();
        let work = Delivery {
            commit: notes.part("commit", &open(), STORED),
            email: Box::pin(async move {
                forever.add("email");
                pending().await
            }),
        };
        let taken: Vec<_> = (1..BACKGROUND_PLACES).map(|_| place(background)).collect();
        if is_prepared {
            place(background).prepare_and_deliver(Box::pin(async { Some(work) }));
        } else {
            place(background).deliver(work).await.unwrap();
        }
        sleep(limit - Duration::from_millis(1)).await;
        assert!(background.reserve("req_test").is_none(), "too early");
        sleep(Duration::from_millis(2)).await;
        drop(taken);
        assert_all_are_free(background).await;
        sleep(limit * 2).await;
        assert_eq!(notes.take(), ["commit", "email"]);
    }
}
