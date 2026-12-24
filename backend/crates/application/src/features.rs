//! Turns provider capabilities into the features a user can rely on
//! (`ARCHITECTURE` §7.6). Whether the server itself is ready is a separate question.

use crate::{
    AccountCapabilities, Capability, ExecutionCapabilities, HistoricalCapabilities,
    InstrumentCapabilities, LiveCapabilities, LiveFeatures, UnavailableReason,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    Instruments,
    HistoricalData,
    LiveQuotes,
    MarketDepth,
    Trading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureStatus {
    Available,
    Unavailable(UnavailableReason),
}

/// The state of every feature. None can be left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureReport {
    pub instruments: FeatureStatus,
    pub historical_data: FeatureStatus,
    pub live_quotes: FeatureStatus,
    pub market_depth: FeatureStatus,
    pub trading: FeatureStatus,
}

impl FeatureReport {
    pub const fn status(&self, feature: Feature) -> FeatureStatus {
        match feature {
            Feature::Instruments => self.instruments,
            Feature::HistoricalData => self.historical_data,
            Feature::LiveQuotes => self.live_quotes,
            Feature::MarketDepth => self.market_depth,
            Feature::Trading => self.trading,
        }
    }

    /// Every feature with its state, always in the same order.
    pub fn entries(&self) -> [(Feature, FeatureStatus); 5] {
        [
            Feature::Instruments,
            Feature::HistoricalData,
            Feature::LiveQuotes,
            Feature::MarketDepth,
            Feature::Trading,
        ]
        .map(|feature| (feature, self.status(feature)))
    }
}

/// The current capabilities of all five providers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub instruments: InstrumentCapabilities,
    /// `None` if the provider is set to `none`.
    pub historical: Option<HistoricalCapabilities>,
    /// `None` if the provider is set to `none`.
    pub live: Option<LiveCapabilities>,
    pub execution: ExecutionCapabilities,
    pub account: AccountCapabilities,
}

/// The only place that decides which features are available.
pub fn feature_report(providers: &ProviderCapabilities) -> FeatureReport {
    let live = providers.live.as_ref().map(|live| &live.features);
    FeatureReport {
        instruments: status(Some(&providers.instruments.features), |_| true),
        historical_data: status(providers.historical.as_ref().map(|h| &h.features), |_| true),
        live_quotes: status(live, |live| live.quotes.is_some()),
        market_depth: status(live, |live| live.depth.is_some()),
        trading: trading_status(providers, live),
    }
}

fn status<T>(
    provider: Option<&Capability<T>>,
    supported: impl FnOnce(&T) -> bool,
) -> FeatureStatus {
    let reason = match provider {
        None => UnavailableReason::Disabled,
        Some(Capability::Unavailable(reason)) => *reason,
        Some(Capability::Available(features)) if supported(features) => {
            return FeatureStatus::Available;
        }
        Some(Capability::Available(_)) => UnavailableReason::NotSupported,
    };
    FeatureStatus::Unavailable(reason)
}

/// Trading has no provider of its own, so whatever is missing is a dependency.
fn trading_status(
    providers: &ProviderCapabilities,
    live: Option<&Capability<LiveFeatures>>,
) -> FeatureStatus {
    let quotes = status(live, |live| live.quotes.is_some_and(|q| q.best_bid_ask));
    let execution = status(Some(&providers.execution.features), |_| true);
    let account = status(Some(&providers.account.features), |_| true);
    if [quotes, execution, account]
        .iter()
        .all(|s| *s == FeatureStatus::Available)
    {
        FeatureStatus::Available
    } else {
        FeatureStatus::Unavailable(UnavailableReason::DependencyUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AccountFeatures, AccountKind, Currency, DataKind, DepthFeatures, ExecutionFeatures,
        ExecutionModel, HistoricalFeatures, InstrumentFeatures, QuoteFeatures, UpdateModel,
    };
    use FeatureStatus::{Available, Unavailable};

    const REASONS: [UnavailableReason; 5] = [
        UnavailableReason::NotImplemented,
        UnavailableReason::Disabled,
        UnavailableReason::NotSupported,
        UnavailableReason::Starting,
        UnavailableReason::DependencyUnavailable,
    ];
    const NO_TRADING: FeatureStatus = Unavailable(UnavailableReason::DependencyUnavailable);
    const ALL_AVAILABLE: FeatureReport = FeatureReport {
        instruments: Available,
        historical_data: Available,
        live_quotes: Available,
        market_depth: Available,
        trading: Available,
    };

    fn live_features() -> LiveFeatures {
        LiveFeatures {
            quotes: Some(QuoteFeatures { best_bid_ask: true }),
            depth: Some(DepthFeatures { levels: 5 }),
            snapshots: true,
            update_model: UpdateModel::Tick,
            max_subscriptions: None,
            delay_seconds: 0,
        }
    }

    fn live(features: Capability<LiveFeatures>) -> Option<LiveCapabilities> {
        Some(LiveCapabilities {
            data_kind: DataKind::Simulated,
            features,
        })
    }

    fn working() -> ProviderCapabilities {
        ProviderCapabilities {
            instruments: InstrumentCapabilities {
                features: Capability::Available(InstrumentFeatures {
                    exchanges: vec![],
                    instrument_types: vec![],
                    incremental_sync: false,
                }),
            },
            historical: Some(HistoricalCapabilities {
                data_kind: DataKind::Simulated,
                features: Capability::Available(HistoricalFeatures {
                    intervals: vec![],
                    volume: true,
                    rate_limit: None,
                }),
            }),
            live: live(Capability::Available(live_features())),
            execution: ExecutionCapabilities {
                features: Capability::Available(ExecutionFeatures {
                    order_types: vec![],
                    product_types: vec![],
                    partial_fills: false,
                    model: ExecutionModel::Synchronous,
                }),
            },
            account: AccountCapabilities {
                features: Capability::Available(AccountFeatures {
                    account_kind: AccountKind::Paper,
                    currency: Currency::Inr,
                    max_active_portfolios: 1,
                    portfolio_reset: true,
                }),
            },
        }
    }

    fn report(change: impl FnOnce(&mut ProviderCapabilities)) -> FeatureReport {
        let mut providers = working();
        change(&mut providers);
        feature_report(&providers)
    }

    #[test]
    fn everything_works_when_every_provider_does() {
        assert_eq!(report(|_| ()), ALL_AVAILABLE);
    }

    /// Every provider with every reason: exactly the features that depend on it are
    /// affected, and its reason is passed on unchanged.
    #[test]
    fn each_reason_reaches_the_features_of_its_provider() {
        for reason in REASONS {
            assert_eq!(
                report(|p| p.instruments.features = Capability::Unavailable(reason)),
                FeatureReport {
                    instruments: Unavailable(reason),
                    ..ALL_AVAILABLE
                }
            );
            assert_eq!(
                report(|p| {
                    p.historical = Some(HistoricalCapabilities {
                        data_kind: DataKind::Real,
                        features: Capability::Unavailable(reason),
                    });
                }),
                FeatureReport {
                    historical_data: Unavailable(reason),
                    ..ALL_AVAILABLE
                }
            );
            assert_eq!(
                report(|p| p.live = live(Capability::Unavailable(reason))),
                FeatureReport {
                    live_quotes: Unavailable(reason),
                    market_depth: Unavailable(reason),
                    trading: NO_TRADING,
                    ..ALL_AVAILABLE
                }
            );
            let no_trading = FeatureReport {
                trading: NO_TRADING,
                ..ALL_AVAILABLE
            };
            assert_eq!(
                report(|p| p.execution.features = Capability::Unavailable(reason)),
                no_trading
            );
            assert_eq!(
                report(|p| p.account.features = Capability::Unavailable(reason)),
                no_trading
            );
        }
    }

    #[test]
    fn a_provider_set_to_none_is_disabled() {
        let disabled = Unavailable(UnavailableReason::Disabled);
        assert_eq!(
            report(|p| p.historical = None),
            FeatureReport {
                historical_data: disabled,
                ..ALL_AVAILABLE
            }
        );
        assert_eq!(
            report(|p| p.live = None),
            FeatureReport {
                live_quotes: disabled,
                market_depth: disabled,
                trading: NO_TRADING,
                ..ALL_AVAILABLE
            }
        );
    }

    #[test]
    fn a_missing_live_channel_is_not_supported() {
        let not_supported = Unavailable(UnavailableReason::NotSupported);
        let with = |features| report(|p| p.live = live(Capability::Available(features)));
        assert_eq!(
            with(LiveFeatures {
                depth: None,
                ..live_features()
            }),
            FeatureReport {
                market_depth: not_supported,
                ..ALL_AVAILABLE
            }
        );
        assert_eq!(
            with(LiveFeatures {
                quotes: None,
                ..live_features()
            }),
            FeatureReport {
                live_quotes: not_supported,
                trading: NO_TRADING,
                ..ALL_AVAILABLE
            }
        );
    }

    #[test]
    fn trading_needs_a_bid_and_ask_but_quotes_do_not() {
        let features = LiveFeatures {
            quotes: Some(QuoteFeatures {
                best_bid_ask: false,
            }),
            ..live_features()
        };
        assert_eq!(
            report(|p| p.live = live(Capability::Available(features))),
            FeatureReport {
                trading: NO_TRADING,
                ..ALL_AVAILABLE
            }
        );
    }

    /// The example in `API_SPECIFICATION` §5.1.
    #[test]
    fn stubs_make_every_feature_unavailable() {
        let reason = UnavailableReason::NotImplemented;
        let stubs = report(|p| {
            p.instruments.features = Capability::Unavailable(reason);
            p.historical = Some(HistoricalCapabilities {
                data_kind: DataKind::Simulated,
                features: Capability::Unavailable(reason),
            });
            p.live = live(Capability::Unavailable(reason));
            p.execution.features = Capability::Unavailable(reason);
            p.account.features = Capability::Unavailable(reason);
        });
        let stub = Unavailable(reason);
        assert_eq!(
            stubs.entries(),
            [
                (Feature::Instruments, stub),
                (Feature::HistoricalData, stub),
                (Feature::LiveQuotes, stub),
                (Feature::MarketDepth, stub),
                (Feature::Trading, NO_TRADING),
            ]
        );
    }
}
