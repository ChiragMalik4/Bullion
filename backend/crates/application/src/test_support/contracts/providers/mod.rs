use std::sync::Arc;

use async_trait::async_trait;
use domain::{InstrumentId, TimeRange};

use super::persistence::PersistenceHarness;
use crate::ports::{
    AccountProvider, CandleRequest, ExecutionProvider, HistoricalDataProvider, InstrumentProvider,
    LiveMarketDataProvider,
};

pub mod account;
pub mod execution;
pub mod historical;
pub mod holdings;
pub mod instrument;
pub mod live;
pub mod unavailable;

/// Connects the account cases to an account provider and the storage it uses.
pub trait AccountProviderHarness: PersistenceHarness {
    /// Must use the storage of this harness, and IDs that [`Samples`] never makes.
    ///
    /// [`Samples`]: crate::test_support::samples::Samples
    fn provider(&self) -> Arc<dyn AccountProvider>;
}

pub trait InstrumentHarness: Send + Sync {
    fn provider(&self) -> Arc<dyn InstrumentProvider>;
}

pub trait HistoricalHarness: Send + Sync {
    fn provider(&self) -> Arc<dyn HistoricalDataProvider>;

    /// A request that is answered with at least three candles.
    fn request(&self) -> CandleRequest;

    /// A range without candles for the instrument and interval of [`request`](Self::request).
    fn empty_range(&self) -> TimeRange;

    fn unknown_instrument(&self) -> InstrumentId;
}

/// Connects the live cases to a provider and to whatever feeds it, such as a simulator
/// or a mock vendor.
#[async_trait]
pub trait LiveHarness: Send + Sync {
    fn provider(&self) -> Arc<dyn LiveMarketDataProvider>;

    /// Two instruments that the provider knows.
    fn instruments(&self) -> [InstrumentId; 2];

    fn unknown_instrument(&self) -> InstrumentId;

    /// Makes the provider send a new quote of the instrument, and a new order book if it
    /// has the channel.
    async fn move_market(&self, id: InstrumentId);

    /// Breaks the feed of the provider.
    async fn lose_feed(&self);

    /// How many subscriptions the provider still serves.
    async fn active_subscriptions(&self) -> usize;
}

pub trait ExecutionHarness: Send + Sync {
    fn provider(&self) -> Arc<dyn ExecutionProvider>;
}

/// For execution providers that can fail on the way. A provider that works only in memory,
/// as the paper adapter will, has no such failures.
#[async_trait]
pub trait FailingExecutionHarness: ExecutionHarness {
    /// The next order is executed or not, but the answer does not arrive.
    async fn lose_next_answer(&self, executed: bool);

    /// The next order definitely does not reach the place of execution.
    async fn refuse_next_order(&self);

    /// How many orders were really executed.
    async fn executed_orders(&self) -> usize;
}

/// Providers that are switched off, not written yet or not ready.
pub trait UnavailableHarness: Send + Sync {
    fn instruments(&self) -> Arc<dyn InstrumentProvider>;

    fn history(&self) -> Arc<dyn HistoricalDataProvider>;

    fn live(&self) -> Arc<dyn LiveMarketDataProvider>;

    fn execution(&self) -> Arc<dyn ExecutionProvider>;

    fn accounts(&self) -> Arc<dyn AccountProvider>;
}
