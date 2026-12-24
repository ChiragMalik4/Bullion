use time::OffsetDateTime;

use super::{IndexValue, Provenance};
use crate::{DomainError, InstrumentId, Price, Quantity};

/// The length of a candle. The set is Proposed (OQ-024).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Interval {
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
    OneHour,
    OneDay,
}

/// The prices of one period, in `V`: a share price or an index level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candle<V> {
    /// Start of the period.
    pub bucket_start: OffsetDateTime,
    pub open: V,
    pub high: V,
    pub low: V,
    pub close: V,
    pub volume: Quantity,
    /// False while the period is still running.
    pub is_complete: bool,
}

/// Share prices and index levels have different units, so a series holds one or the
/// other and never a mixture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Candles {
    Price(Vec<Candle<Price>>),
    Index(Vec<Candle<IndexValue>>),
}

/// Candles of one instrument and interval, oldest first. May be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandleSeries {
    instrument_id: InstrumentId,
    interval: Interval,
    candles: Candles,
    provenance: Provenance,
}

impl CandleSeries {
    pub fn new(
        instrument_id: InstrumentId,
        interval: Interval,
        candles: Candles,
        provenance: Provenance,
    ) -> Result<Self, DomainError> {
        match &candles {
            Candles::Price(candles) => validate(candles)?,
            Candles::Index(candles) => validate(candles)?,
        }
        Ok(Self {
            instrument_id,
            interval,
            candles,
            provenance,
        })
    }

    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn interval(&self) -> Interval {
        self.interval
    }

    pub const fn candles(&self) -> &Candles {
        &self.candles
    }

    pub const fn provenance(&self) -> &Provenance {
        &self.provenance
    }
}

fn validate<V: PartialOrd>(candles: &[Candle<V>]) -> Result<(), DomainError> {
    for candle in candles {
        let range = &candle.low..=&candle.high;
        if !range.contains(&&candle.open) || !range.contains(&&candle.close) {
            return Err(DomainError::PriceOutsideRange);
        }
    }
    if !candles.is_sorted_by(|a, b| a.bucket_start < b.bucket_start) {
        return Err(DomainError::UnorderedCandles);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::super::test_support::{origin, price};
    use super::super::{Freshness, SourceType};
    use super::*;

    fn candle(minute: i64, [open, high, low, close]: [i64; 4]) -> Candle<Price> {
        Candle {
            bucket_start: OffsetDateTime::UNIX_EPOCH + Duration::minutes(minute),
            open: price(open),
            high: price(high),
            low: price(low),
            close: price(close),
            volume: Quantity::ZERO,
            is_complete: true,
        }
    }

    fn series(candles: Candles) -> Result<CandleSeries, DomainError> {
        let provenance = Provenance::new(
            origin(SourceType::SyntheticHistorical),
            Freshness::NotApplicable,
        );
        let id = InstrumentId::from_uuid(uuid::Uuid::nil());
        CandleSeries::new(id, Interval::OneMinute, candles, provenance.unwrap())
    }

    #[test]
    fn open_and_close_lie_between_low_and_high() {
        let one = |prices| series(Candles::Price(vec![candle(0, prices)]));
        assert!(one([10, 12, 9, 11]).is_ok());
        assert!(one([10, 10, 10, 10]).is_ok());
        for prices in [
            [13, 12, 9, 11],
            [8, 12, 9, 11],
            [10, 12, 9, 13],
            [10, 12, 9, 8],
        ] {
            assert_eq!(one(prices), Err(DomainError::PriceOutsideRange));
        }
    }

    #[test]
    fn candles_are_oldest_first_and_unique() {
        let at = |minutes: &[i64]| {
            let candles = minutes.iter().map(|&m| candle(m, [1, 1, 1, 1])).collect();
            series(Candles::Price(candles))
        };
        assert!(at(&[]).is_ok());
        assert!(at(&[0, 1, 5]).is_ok());
        assert_eq!(at(&[1, 0]), Err(DomainError::UnorderedCandles));
        assert_eq!(at(&[1, 1]), Err(DomainError::UnorderedCandles));
    }

    #[test]
    fn index_series_are_checked_too() {
        let level = |points| IndexValue::from_hundredths(points).unwrap();
        let wrong = Candle {
            bucket_start: OffsetDateTime::UNIX_EPOCH,
            open: level(3),
            high: level(2),
            low: level(1),
            close: level(1),
            volume: Quantity::ZERO,
            is_complete: true,
        };
        assert_eq!(
            series(Candles::Index(vec![wrong])),
            Err(DomainError::PriceOutsideRange)
        );
    }
}
