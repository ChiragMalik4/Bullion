use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use application::ports::{
    Background, BackgroundPlace, CommitError, Delivery, EmailSenderError, Work,
};
use domain::policy::{BACKGROUND_AT_ONCE, BACKGROUND_PLACES, EMAIL_SENDING_LIMIT};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::{Instrument as _, Span, error_span, warn};

/// Tasks of the Tokio runtime, at most 100, of which 4 send or prepare at the same time
/// (M6-6). They live in memory only: what has not been sent when the server ends is lost.
#[derive(Clone)]
pub struct TokioBackground(Arc<Inner>);

struct Inner {
    /// One for every reservation, waiting task and running task.
    places: Arc<Semaphore>,
    turns: Arc<Semaphore>,
    tasks: Mutex<JoinSet<()>>,
}

impl Default for TokioBackground {
    fn default() -> Self {
        Self(Arc::new(Inner {
            places: Arc::new(Semaphore::new(BACKGROUND_PLACES)),
            turns: Arc::new(Semaphore::new(BACKGROUND_AT_ONCE)),
            tasks: Mutex::default(),
        }))
    }
}

impl TokioBackground {
    /// Gives no more places from the first time this is polled, and ends when every place that
    /// was given has been freed.
    pub async fn finish(&self) {
        // The semaphore is fair, so nobody gets a place while this waits for all of them.
        let all = self.0.places.acquire_many(BACKGROUND_PLACES as u32).await;
        // Kept for good.
        if let Ok(all) = all {
            all.forget();
        }
    }

    /// Drops every task that is left, wherever it is, and returns how many there were. A
    /// transaction that has not been committed is rolled back.
    pub async fn stop(&self) -> usize {
        let mut tasks = std::mem::take(&mut *self.0.tasks());
        while tasks.try_join_next().is_some() {}
        let left = tasks.len();
        tasks.shutdown().await;
        left
    }
}

impl Inner {
    /// No code can panic while it holds this lock.
    fn tasks(&self) -> std::sync::MutexGuard<'_, JoinSet<()>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks();
        // Forgets those that ended. A panic was logged where it happened.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(task);
    }
}

impl Background for TokioBackground {
    fn reserve(&self, request_id: &str) -> Option<Box<dyn BackgroundPlace>> {
        let place = self.0.places.clone().try_acquire_owned().ok()?;
        Some(Box::new(Place {
            inner: self.0.clone(),
            // Not part of the span of the request, which may end first.
            span: error_span!(parent: None, "background", request_id),
            _place: place,
        }))
    }
}

/// Moves into the task, which drops it at its end, also in a panic.
struct Place {
    inner: Arc<Inner>,
    span: Span,
    _place: OwnedSemaphorePermit,
}

impl BackgroundPlace for Place {
    fn deliver(self: Box<Self>, delivery: Delivery) -> Work<Result<(), CommitError>> {
        let (report, result) = oneshot::channel();
        let (inner, span) = (self.inner.clone(), self.span.clone());
        let task = async move {
            let Delivery { commit, email } = delivery;
            let committed = commit.await;
            let is_stored = committed.is_ok();
            // The request may have ended. That changes nothing.
            let _ = report.send(committed);
            if is_stored {
                // Never closed.
                let _turn = self.inner.turns.acquire().await;
                send(email).await;
            }
        };
        inner.start(task.instrument(span));
        // Without a report, nobody knows how far the task came.
        Box::pin(async { result.await.unwrap_or(Err(CommitError::OutcomeUnknown)) })
    }

    fn prepare_and_deliver(self: Box<Self>, prepare: Work<Option<Delivery>>) {
        let (inner, span) = (self.inner.clone(), self.span.clone());
        let task = async move {
            let _turn = self.inner.turns.acquire().await;
            let Some(Delivery { commit, email }) = prepare.await else {
                return;
            };
            match commit.await {
                Ok(()) => send(email).await,
                Err(error) => warn!(reason = %error, "a code was not stored for certain"),
            }
        };
        inner.start(task.instrument(span));
    }
}

/// Tries once. The log says neither to whom nor what.
async fn send(email: Work<Result<(), EmailSenderError>>) {
    const LIMIT: Duration = EMAIL_SENDING_LIMIT.unsigned_abs();
    match timeout(LIMIT, email).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => warn!(reason = %error, "an email was lost"),
        Err(_) => warn!("sending an email took too long, so it may be lost"),
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use application::test_support::contracts;

    use super::*;

    macro_rules! run {
        ($suite:ident :: $case:ident) => {
            #[tokio::test(start_paused = true)]
            async fn $case() {
                contracts::$suite::$case(&TokioBackground::default()).await;
            }
        };
    }
    application::background_contract!(run);

    fn forever() -> Delivery {
        Delivery {
            commit: Box::pin(async { Ok(()) }),
            email: Box::pin(pending()),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn finishing_waits_for_every_place_and_gives_no_more() {
        let background = TokioBackground::default();
        let waiting = background.reserve("req_1").unwrap();
        background
            .reserve("req_2")
            .unwrap()
            .deliver(forever())
            .await
            .unwrap();
        let finishing = tokio::spawn({
            let background = background.clone();
            async move { background.finish().await }
        });
        tokio::task::yield_now().await;
        assert!(background.reserve("req_3").is_none());
        // A place that was given before can still be used.
        waiting.deliver(forever()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert!(!finishing.is_finished());
        finishing.await.unwrap();
        assert!(background.reserve("req_3").is_none());
        assert_eq!(background.stop().await, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_drops_what_is_left() {
        let background = TokioBackground::default();
        let (gone, is_gone) = oneshot::channel::<()>();
        let delivery = Delivery {
            commit: Box::pin(async move {
                let _held = gone;
                pending().await
            }),
            email: Box::pin(async { unreachable!("nothing was committed") }),
        };
        let result = background.reserve("req_1").unwrap().deliver(delivery);
        background
            .reserve("req_2")
            .unwrap()
            .deliver(forever())
            .await
            .unwrap();
        assert_eq!(background.stop().await, 2);
        assert_eq!(result.await, Err(CommitError::OutcomeUnknown));
        assert!(is_gone.await.is_err());
        assert_eq!(background.0.places.available_permits(), BACKGROUND_PLACES);
    }
}
