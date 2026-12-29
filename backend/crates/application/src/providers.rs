//! The five providers of a running server, and the only way to get them accepted.

use std::sync::Arc;

use crate::ports::{
    AccountManagement, AccountProvider, ExecutionProvider, HistoricalDataProvider,
    InstrumentProvider, LiveMarketDataProvider,
};
use crate::{
    Capability, DataModeViolation, DataSources, FeatureReport, LiveCapabilities, MarketDataMode,
    ProviderCapabilities, check_data_mode, feature_report,
};

/// The configured providers, not yet checked. Nothing accepts them in this form.
pub struct Providers {
    pub instruments: Arc<dyn InstrumentProvider>,
    /// `None` if the provider is set to `none`.
    pub historical: Option<Arc<dyn HistoricalDataProvider>>,
    /// `None` if the provider is set to `none`.
    pub live: Option<Arc<dyn LiveMarketDataProvider>>,
    pub execution: Arc<dyn ExecutionProvider>,
    pub account: Arc<dyn AccountProvider>,
}

/// Why the providers may not run together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalError {
    /// The data-mode policy refuses the market-data providers.
    DataMode(Vec<DataModeViolation>),
    /// The live provider works but has no best bid and ask, which paper execution needs.
    /// One that is unavailable is accepted: trading is then unavailable too.
    NoBidAndAsk,
}

/// Providers that passed the data-mode policy. [`approve`](Self::approve) is the only way
/// to make one, so whatever needs this type cannot run with refused providers. It cannot be
/// put together by hand:
///
/// ```compile_fail,E0451
/// # use application::{ApprovedProviders, MarketDataMode, Providers};
/// fn skip_the_policy(providers: Providers) -> ApprovedProviders {
///     ApprovedProviders { mode: MarketDataMode::Real, providers }
/// }
/// ```
///
/// Nor exchanged afterwards or taken out. In particular, whoever holds this cannot lock an
/// account without the service that is responsible for it (ADR-0008):
///
/// ```compile_fail,E0616
/// # use application::{ApprovedProviders, Providers};
/// fn exchange(approved: &mut ApprovedProviders, others: Providers) {
///     approved.providers = others;
/// }
/// ```
pub struct ApprovedProviders {
    mode: MarketDataMode,
    providers: Providers,
}

impl ApprovedProviders {
    /// Applies the data-mode policy to what the providers declare about themselves, then
    /// checks that paper trading can work with the live provider. `recorded` is the mode of
    /// the database, or `None` if it is not recorded.
    pub fn approve(
        providers: Providers,
        mode: MarketDataMode,
        recorded: Option<MarketDataMode>,
    ) -> Result<Self, ApprovalError> {
        let live = providers.live.as_ref().map(|live| live.capabilities());
        let historical = providers.historical.as_ref().map(|h| h.capabilities());
        check_data_mode(DataSources {
            mode,
            historical: historical.map(|h| h.data_kind),
            live: live.as_ref().map(|l| l.data_kind),
            recorded,
        })
        .map_err(ApprovalError::DataMode)?;
        if live.is_some_and(|live| lacks_bid_and_ask(&live)) {
            return Err(ApprovalError::NoBidAndAsk);
        }
        Ok(Self { mode, providers })
    }

    pub const fn mode(&self) -> MarketDataMode {
        self.mode
    }

    /// Only for the use cases in this crate that open or reset accounts (ADR-0008).
    pub(crate) fn account_management(&self) -> Arc<dyn AccountManagement> {
        self.providers.account.clone()
    }

    /// What works at this moment. Asks every provider again, because the answer may change
    /// while the server runs.
    pub fn feature_report(&self) -> FeatureReport {
        let providers = &self.providers;
        feature_report(&ProviderCapabilities {
            instruments: providers.instruments.capabilities(),
            historical: providers.historical.as_ref().map(|h| h.capabilities()),
            live: providers.live.as_ref().map(|l| l.capabilities()),
            execution: providers.execution.capabilities(),
            account: providers.account.capabilities(),
        })
    }
}

fn lacks_bid_and_ask(live: &LiveCapabilities) -> bool {
    match &live.features {
        Capability::Available(features) => !features.quotes.is_some_and(|q| q.best_bid_ask),
        Capability::Unavailable(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use domain::{CandleSeries, InstrumentId};
    use futures_core::stream::BoxStream;

    use super::*;
    use crate::ports::{
        CandleRequest, MarketEvent, MarketSnapshot, ProviderError, SubscriptionRequest,
    };
    use crate::test_support::fakes::{
        FakeAccountProvider, FakeExecutionProvider, FakeInstrumentProvider, FixedClock,
        InMemoryStore, Mode, SequentialIds,
    };
    use crate::test_support::samples::{at, catalogue};
    use crate::{
        DataKind, Feature, FeatureStatus, HistoricalCapabilities, HistoricalFeatures, LiveFeatures,
        QuoteFeatures, UnavailableReason, UpdateModel,
    };
    use MarketDataMode::{Real, Simulated};

    /// A provider of which only the capabilities matter.
    struct Declares<T>(T);

    #[async_trait]
    impl HistoricalDataProvider for Declares<HistoricalCapabilities> {
        fn capabilities(&self) -> HistoricalCapabilities {
            self.0.clone()
        }

        async fn get_candles(&self, _: CandleRequest) -> Result<CandleSeries, ProviderError> {
            unreachable!("the approval reads no data")
        }
    }

    #[async_trait]
    impl LiveMarketDataProvider for Declares<LiveCapabilities> {
        fn capabilities(&self) -> LiveCapabilities {
            self.0.clone()
        }

        async fn subscribe(
            &self,
            _: SubscriptionRequest,
        ) -> Result<BoxStream<'static, MarketEvent>, ProviderError> {
            unreachable!("the approval reads no data")
        }

        async fn snapshot(&self, _: InstrumentId) -> Result<MarketSnapshot, ProviderError> {
            unreachable!("the approval reads no data")
        }
    }

    fn historical(data_kind: DataKind) -> Option<Arc<dyn HistoricalDataProvider>> {
        let features = Capability::Available(HistoricalFeatures {
            intervals: vec![],
            volume: true,
            rate_limit: None,
        });
        Some(Arc::new(Declares(HistoricalCapabilities {
            data_kind,
            features,
        })))
    }

    fn live_with(
        data_kind: DataKind,
        quotes: Option<QuoteFeatures>,
    ) -> Option<Arc<dyn LiveMarketDataProvider>> {
        let features = Capability::Available(LiveFeatures {
            quotes,
            depth: None,
            snapshots: false,
            update_model: UpdateModel::Tick,
            max_subscriptions: None,
            delay_seconds: 0,
        });
        Some(Arc::new(Declares(LiveCapabilities {
            data_kind,
            features,
        })))
    }

    fn live(data_kind: DataKind) -> Option<Arc<dyn LiveMarketDataProvider>> {
        live_with(data_kind, Some(QuoteFeatures { best_bid_ask: true }))
    }

    fn providers(
        historical: Option<Arc<dyn HistoricalDataProvider>>,
        live: Option<Arc<dyn LiveMarketDataProvider>>,
    ) -> Providers {
        let ids = SequentialIds::new(1);
        let store = InMemoryStore::new(std::time::Duration::from_secs(1));
        let clock = Arc::new(FixedClock::new(at(0)));
        Providers {
            instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
            historical,
            live,
            execution: Arc::new(FakeExecutionProvider::default()),
            account: Arc::new(FakeAccountProvider::new(
                Arc::new(store),
                Arc::new(ids),
                clock,
            )),
        }
    }

    /// What the providers declare reaches the policy, each feed in its own place.
    #[test]
    fn approval_gives_the_same_answer_as_the_policy() {
        let kinds = [Some(DataKind::Simulated), Some(DataKind::Real), None];
        for mode in [Simulated, Real] {
            for past in kinds {
                for now in kinds {
                    for recorded in [None, Some(Simulated), Some(Real)] {
                        let expected = check_data_mode(DataSources {
                            mode,
                            historical: past,
                            live: now,
                            recorded,
                        });
                        let pair = providers(past.and_then(historical), now.and_then(live));
                        let approved = ApprovedProviders::approve(pair, mode, recorded);
                        assert_eq!(
                            approved.map(|a| a.mode()),
                            expected.map(|()| mode).map_err(ApprovalError::DataMode)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_working_live_provider_needs_a_bid_and_ask() {
        let without = QuoteFeatures {
            best_bid_ask: false,
        };
        for quotes in [None, Some(without)] {
            let feed = live_with(DataKind::Simulated, quotes);
            let pair = providers(historical(DataKind::Simulated), feed);
            let refused = ApprovedProviders::approve(pair, Simulated, None).err();
            assert_eq!(refused, Some(ApprovalError::NoBidAndAsk));
        }
    }

    #[test]
    fn an_unavailable_live_provider_is_accepted_and_stops_trading_only() {
        let reason = UnavailableReason::Starting;
        let feed = Declares(LiveCapabilities {
            data_kind: DataKind::Simulated,
            features: Capability::Unavailable(reason),
        });
        let pair = providers(historical(DataKind::Simulated), Some(Arc::new(feed)));
        let approved = ApprovedProviders::approve(pair, Simulated, None);
        let report = approved.ok().unwrap().feature_report();
        let missing = FeatureStatus::Unavailable(UnavailableReason::DependencyUnavailable);
        assert_eq!(
            report.status(Feature::Instruments),
            FeatureStatus::Available
        );
        assert_eq!(report.historical_data, FeatureStatus::Available);
        assert_eq!(report.live_quotes, FeatureStatus::Unavailable(reason));
        assert_eq!(report.trading, missing);
    }

    /// A feed that is switched off is reported as disabled, never replaced.
    #[test]
    fn a_feed_set_to_none_is_reported_as_disabled() {
        let disabled = FeatureStatus::Unavailable(UnavailableReason::Disabled);
        let approve = |pair| ApprovedProviders::approve(pair, Real, None).ok().unwrap();
        let report = approve(providers(historical(DataKind::Real), None)).feature_report();
        assert_eq!(report.historical_data, FeatureStatus::Available);
        assert_eq!(report.live_quotes, disabled);
        let report = approve(providers(None, live(DataKind::Real))).feature_report();
        assert_eq!(report.historical_data, disabled);
        assert_eq!(report.live_quotes, FeatureStatus::Available);
        assert_eq!(report.trading, FeatureStatus::Available);
    }

    #[test]
    fn the_report_follows_a_provider_that_changes() {
        let mut pair = providers(historical(DataKind::Simulated), live(DataKind::Simulated));
        let execution = Arc::new(FakeExecutionProvider::default());
        pair.execution = execution.clone();
        let approved = ApprovedProviders::approve(pair, Simulated, None);
        let approved = approved.ok().unwrap();
        assert_eq!(approved.feature_report().trading, FeatureStatus::Available);
        execution.set_mode(Mode::Unavailable(UnavailableReason::Starting));
        assert_ne!(approved.feature_report().trading, FeatureStatus::Available);
    }
}
