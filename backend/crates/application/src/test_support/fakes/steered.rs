use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;

use tokio::sync::Semaphore;

use crate::ports::{Background, BackgroundPlace, CommitError, Delivery, Work};

/// Where a request or its task can be made to wait or to panic. The numbers are the cases of
/// ADR-0010.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Point {
    /// 6a, in the request. Cannot be held.
    BeforeHandover,
    /// 7, in the request. Can be held only while it waits for a result.
    AfterHandover,
    /// In the task, before it asks anything. Only for work that is prepared there.
    BeforePreparing,
    /// 6b, in the task.
    BeforeCommit,
    /// 6c: the commit has begun, and nobody has seen how it ended.
    DuringCommit,
    /// 6d: it has ended, and nobody was told.
    AfterCommit,
    /// 6e: the request knows the result, if there is one.
    BeforeSending,
    /// 6f: the sender has the email, but has not answered.
    Sending,
}

/// Passes everything on to another background, and stops or panics where a test wants it.
#[derive(Clone)]
pub struct SteeredBackground {
    inner: Arc<dyn Background>,
    plan: Arc<Plan>,
}

#[derive(Default)]
struct Plan {
    panics: Mutex<HashSet<Point>>,
    held: Mutex<HashMap<Point, Arc<Semaphore>>>,
    reached: Mutex<Vec<Point>>,
}

/// A planned panic must not make the plan unusable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Plan {
    fn pass_at_once(&self, point: Point) {
        lock(&self.reached).push(point);
        let is_planned = lock(&self.panics).remove(&point);
        assert!(!is_planned, "planned: {point:?}");
    }

    async fn pass(&self, point: Point) {
        let gate = lock(&self.held).get(&point).cloned();
        if let Some(gate) = gate {
            lock(&self.reached).push(point);
            // Opened by closing it.
            let _open = gate.acquire().await;
            lock(&self.reached).pop_if(|last| *last == point);
        }
        self.pass_at_once(point);
    }
}

impl SteeredBackground {
    pub fn new(inner: Arc<dyn Background>) -> Self {
        Self {
            inner,
            plan: Arc::default(),
        }
    }

    /// Whoever comes there next panics, once.
    pub fn panic_at(&self, point: Point) {
        lock(&self.plan.panics).insert(point);
    }

    /// Everybody waits there from now on.
    pub fn hold_at(&self, point: Point) {
        lock(&self.plan.held).insert(point, Arc::new(Semaphore::new(0)));
    }

    pub fn release(&self, point: Point) {
        if let Some(gate) = lock(&self.plan.held).remove(&point) {
            gate.close();
        }
    }

    /// Every point since the last call, in order.
    pub fn take_reached(&self) -> Vec<Point> {
        std::mem::take(&mut *lock(&self.plan.reached))
    }

    pub fn has_reached(&self, point: Point) -> bool {
        lock(&self.plan.reached).contains(&point)
    }
}

impl Background for SteeredBackground {
    fn reserve(&self, request_id: &str) -> Option<Box<dyn BackgroundPlace>> {
        let inner = self.inner.reserve(request_id)?;
        let plan = self.plan.clone();
        Some(Box::new(SteeredPlace { inner, plan }))
    }
}

struct SteeredPlace {
    inner: Box<dyn BackgroundPlace>,
    plan: Arc<Plan>,
}

fn steered(plan: Arc<Plan>, delivery: Delivery) -> Delivery {
    let Delivery {
        mut commit,
        mut email,
    } = delivery;
    let sending = plan.clone();
    Delivery {
        commit: Box::pin(async move {
            plan.pass(Point::BeforeCommit).await;
            // Begins it, and with PostgreSQL has sent the statement then.
            let begun = poll_fn(|context| Poll::Ready(commit.as_mut().poll(context))).await;
            plan.pass(Point::DuringCommit).await;
            let ended = match begun {
                Poll::Ready(ended) => ended,
                Poll::Pending => commit.await,
            };
            plan.pass(Point::AfterCommit).await;
            ended
        }),
        email: Box::pin(async move {
            sending.pass(Point::BeforeSending).await;
            let begun = poll_fn(|context| Poll::Ready(email.as_mut().poll(context))).await;
            sending.pass(Point::Sending).await;
            match begun {
                Poll::Ready(ended) => ended,
                Poll::Pending => email.await,
            }
        }),
    }
}

impl BackgroundPlace for SteeredPlace {
    fn deliver(self: Box<Self>, delivery: Delivery) -> Work<Result<(), CommitError>> {
        let Self { inner, plan } = *self;
        plan.pass_at_once(Point::BeforeHandover);
        let result = inner.deliver(steered(plan.clone(), delivery));
        Box::pin(async move {
            plan.pass(Point::AfterHandover).await;
            result.await
        })
    }

    fn prepare_and_deliver(self: Box<Self>, prepare: Work<Option<Delivery>>) {
        let Self { inner, plan } = *self;
        plan.pass_at_once(Point::BeforeHandover);
        let task = plan.clone();
        inner.prepare_and_deliver(Box::pin(async move {
            task.pass(Point::BeforePreparing).await;
            prepare.await.map(|delivery| steered(task, delivery))
        }));
        plan.pass_at_once(Point::AfterHandover);
    }
}
