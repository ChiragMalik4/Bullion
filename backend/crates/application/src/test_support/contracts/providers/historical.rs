use domain::{Candles, Interval, TimeRange};
use time::OffsetDateTime;

use super::HistoricalHarness;
use crate::ports::{CandleRequest, ProviderErrorKind};
use crate::{Capability, DataKind};

const INTERVALS: [Interval; 5] = [
    Interval::OneMinute,
    Interval::FiveMinutes,
    Interval::FifteenMinutes,
    Interval::OneHour,
    Interval::OneDay,
];

fn supported(h: &impl HistoricalHarness) -> Vec<Interval> {
    let Capability::Available(features) = h.provider().capabilities().features else {
        panic!("the provider is unavailable");
    };
    features.intervals.iter().map(|i| i.interval).collect()
}

fn starts(candles: &Candles) -> Vec<OffsetDateTime> {
    match candles {
        Candles::Price(candles) => candles.iter().map(|c| c.bucket_start).collect(),
        Candles::Index(candles) => candles.iter().map(|c| c.bucket_start).collect(),
    }
}

pub async fn candles_match_the_request_and_the_data_kind(h: &impl HistoricalHarness) {
    let provider = h.provider();
    let request = h.request();
    let series = provider.get_candles(request).await.unwrap();
    assert_eq!(series.instrument_id(), request.instrument_id);
    assert_eq!(series.interval(), request.interval);
    let simulated = provider.capabilities().data_kind == DataKind::Simulated;
    assert_eq!(series.provenance().is_simulated(), simulated);
    let starts = starts(series.candles());
    assert!(starts.len() >= 3);
    assert!(starts.iter().all(|start| request.range.contains(*start)));
}

pub async fn the_range_excludes_its_end(h: &impl HistoricalHarness) {
    let provider = h.provider();
    let request = h.request();
    let all = provider.get_candles(request).await.unwrap();
    let all = starts(all.candles());
    let range = TimeRange::new(all[1], all[2]).unwrap();
    let request = CandleRequest { range, ..request };
    let some = provider.get_candles(request).await.unwrap();
    assert_eq!(starts(some.candles()), [all[1]]);
}

pub async fn a_range_without_candles_is_empty(h: &impl HistoricalHarness) {
    let request = CandleRequest {
        range: h.empty_range(),
        ..h.request()
    };
    let series = h.provider().get_candles(request).await.unwrap();
    assert!(starts(series.candles()).is_empty());
}

pub async fn unsupported_intervals_are_refused(h: &impl HistoricalHarness) {
    let supported = supported(h);
    assert!(supported.contains(&h.request().interval));
    for interval in INTERVALS.into_iter().filter(|i| !supported.contains(i)) {
        let request = CandleRequest {
            interval,
            ..h.request()
        };
        let error = h.provider().get_candles(request).await.unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Unsupported);
        assert!(!error.retryable);
    }
}

pub async fn an_unknown_instrument_is_not_found(h: &impl HistoricalHarness) {
    let request = CandleRequest {
        instrument_id: h.unknown_instrument(),
        ..h.request()
    };
    let error = h.provider().get_candles(request).await.unwrap_err();
    assert_eq!(error.kind, ProviderErrorKind::NotFound);
}
