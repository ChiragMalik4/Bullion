use std::sync::Arc;

use domain::policy::{BACKGROUND_AT_ONCE, BACKGROUND_PLACES, EMAIL_SENDING_LIMIT};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::timeout;

use crate::ports::{Background, BackgroundPlace, CommitError, Delivery, Work};

/// Tasks of the runtime of the test. They end with it.
#[derive(Debug, Clone)]
pub struct FakeBackground {
    places: Arc<Semaphore>,
    turns: Arc<Semaphore>,
}

impl Default for FakeBackground {
    fn default() -> Self {
        Self {
            places: Arc::new(Semaphore::new(BACKGROUND_PLACES)),
            turns: Arc::new(Semaphore::new(BACKGROUND_AT_ONCE)),
        }
    }
}

impl FakeBackground {
    /// How many places nobody has.
    pub fn free(&self) -> usize {
        self.places.available_permits()
    }
}

struct FakePlace {
    turns: Arc<Semaphore>,
    _place: OwnedSemaphorePermit,
}

impl Background for FakeBackground {
    fn reserve(&self, _: &str) -> Option<Box<dyn BackgroundPlace>> {
        let place = self.places.clone().try_acquire_owned().ok()?;
        Some(Box::new(FakePlace {
            turns: self.turns.clone(),
            _place: place,
        }))
    }
}

impl BackgroundPlace for FakePlace {
    fn deliver(self: Box<Self>, delivery: Delivery) -> Work<Result<(), CommitError>> {
        let (report, result) = oneshot::channel();
        tokio::spawn(async move {
            let Delivery { commit, email } = delivery;
            let committed = commit.await;
            let is_stored = committed.is_ok();
            let _ = report.send(committed);
            if is_stored {
                let _turn = self.turns.acquire().await;
                let _ = timeout(EMAIL_SENDING_LIMIT.unsigned_abs(), email).await;
            }
        });
        Box::pin(async { result.await.unwrap_or(Err(CommitError::OutcomeUnknown)) })
    }

    fn prepare_and_deliver(self: Box<Self>, prepare: Work<Option<Delivery>>) {
        tokio::spawn(async move {
            let _turn = self.turns.acquire().await;
            let Some(Delivery { commit, email }) = prepare.await else {
                return;
            };
            if commit.await.is_ok() {
                let _ = timeout(EMAIL_SENDING_LIMIT.unsigned_abs(), email).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::contracts;

    macro_rules! run {
        ($suite:ident :: $case:ident) => {
            #[tokio::test(start_paused = true)]
            async fn $case() {
                contracts::$suite::$case(&FakeBackground::default()).await;
            }
        };
    }
    crate::background_contract!(run);
}
