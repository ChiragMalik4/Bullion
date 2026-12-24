use async_trait::async_trait;
use domain::{Candle, CandleSeries, Candles, Interval, TimeRange};
use time::Duration;

use super::mode::{Mode, Switch};
use crate::ports::{CandleRequest, HistoricalDataProvider, ProviderError, ProviderErrorKind};
use crate::{DataKind, HistoricalCapabilities, HistoricalFeatures, IntervalSupport};

/// Returns candles from the series it was given. It supports the intervals that occur in
/// them.
#[derive(Debug)]
pub struct FakeHistoricalProvider {
    switch: Switch,
    series: Vec<CandleSeries>,
}

impl FakeHistoricalProvider {
    pub fn new(series: Vec<CandleSeries>) -> Self {
        Self {
            switch: Switch::working("fake-history"),
            series,
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.switch.set(mode);
    }

    fn intervals(&self) -> Vec<Interval> {
        let mut intervals = Vec::new();
        for series in &self.series {
            if !intervals.contains(&series.interval()) {
                intervals.push(series.interval());
            }
        }
        intervals
    }
}

fn within<V: Copy>(candles: &[Candle<V>], range: TimeRange) -> Vec<Candle<V>> {
    let candles = candles.iter().filter(|c| range.contains(c.bucket_start));
    candles.copied().collect()
}

#[async_trait]
impl HistoricalDataProvider for FakeHistoricalProvider {
    fn capabilities(&self) -> HistoricalCapabilities {
        let features = self.switch.capability(|| {
            let intervals = self
                .intervals()
                .into_iter()
                .map(|interval| IntervalSupport {
                    interval,
                    max_lookback: Duration::days(30),
                });
            HistoricalFeatures {
                intervals: intervals.collect(),
                volume: true,
                rate_limit: None,
            }
        });
        HistoricalCapabilities {
            data_kind: DataKind::Simulated,
            features,
        }
    }

    async fn get_candles(&self, request: CandleRequest) -> Result<CandleSeries, ProviderError> {
        self.switch.check()?;
        if !self.intervals().contains(&request.interval) {
            return Err(self.switch.error(ProviderErrorKind::Unsupported));
        }
        let mut series = self.series.iter();
        let stored = series
            .find(|s| {
                s.instrument_id() == request.instrument_id && s.interval() == request.interval
            })
            .ok_or_else(|| self.switch.error(ProviderErrorKind::NotFound))?;
        let candles = match stored.candles() {
            Candles::Price(candles) => Candles::Price(within(candles, request.range)),
            Candles::Index(candles) => Candles::Index(within(candles, request.range)),
        };
        CandleSeries::new(
            request.instrument_id,
            request.interval,
            candles,
            stored.provenance().clone(),
        )
        .map_err(|_| self.switch.error(ProviderErrorKind::InvalidResponse))
    }
}
