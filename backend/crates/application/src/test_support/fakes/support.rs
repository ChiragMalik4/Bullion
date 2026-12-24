use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use domain::{InstrumentId, Quote};
use time::OffsetDateTime;
use uuid::{Builder, Uuid};

use crate::ports::{Clock, IdGenerator, QuoteSource};

/// A clock that moves only when a test sets it.
#[derive(Debug)]
pub struct FixedClock(Mutex<OffsetDateTime>);

impl FixedClock {
    pub fn new(now: OffsetDateTime) -> Self {
        Self(Mutex::new(now))
    }

    pub fn set(&self, now: OffsetDateTime) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }
}

impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The same IDs in the same order in every run, in the form of a UUIDv7. Generators
/// with different series never produce the same ID.
#[derive(Debug)]
pub struct SequentialIds {
    series: u16,
    next: AtomicU64,
}

impl SequentialIds {
    pub fn new(series: u16) -> Self {
        Self {
            series,
            next: AtomicU64::new(1),
        }
    }
}

impl IdGenerator for SequentialIds {
    fn new_id(&self) -> Uuid {
        let count = self.next.fetch_add(1, Ordering::Relaxed);
        let mut random = [0; 10];
        random[..2].copy_from_slice(&self.series.to_be_bytes());
        random[2..].copy_from_slice(&count.to_be_bytes());
        Builder::from_unix_timestamp_millis(count, &random).into_uuid()
    }
}

/// The latest quotes, as a test sets them.
#[derive(Debug, Default)]
pub struct FixedQuotes(Mutex<HashMap<InstrumentId, Quote>>);

impl FixedQuotes {
    pub fn set(&self, quote: Quote) {
        let mut quotes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        quotes.insert(quote.instrument_id(), quote);
    }
}

impl QuoteSource for FixedQuotes {
    fn latest_quote(&self, instrument_id: InstrumentId) -> Option<Quote> {
        let quotes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        quotes.get(&instrument_id).cloned()
    }
}
