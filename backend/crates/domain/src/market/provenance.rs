use std::sync::Arc;

use time::OffsetDateTime;

use crate::DomainError;

/// What kind of data a record is (`ARCHITECTURE` §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceType {
    /// Real company or listing information.
    RealReference,
    RealHistorical,
    /// Real live or delayed market data.
    RealLive,
    SyntheticHistorical,
    SimulatedLive,
    /// Simulated execution of a user's order.
    PaperExecution,
}

impl SourceType {
    /// Derived from the type, so that a label can never contradict it.
    pub const fn is_simulated(self) -> bool {
        match self {
            Self::RealReference | Self::RealHistorical | Self::RealLive => false,
            Self::SyntheticHistorical | Self::SimulatedLive | Self::PaperExecution => true,
        }
    }

    /// Whether records of this type come from a live feed.
    pub const fn is_live(self) -> bool {
        match self {
            Self::RealLive | Self::SimulatedLive => true,
            Self::RealReference
            | Self::RealHistorical
            | Self::SyntheticHistorical
            | Self::PaperExecution => false,
        }
    }
}

/// Bullion's own stable code for a provider, such as `bullion-simulator`: lower-case
/// letters, digits and hyphens.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProviderCode(Arc<str>);

impl ProviderCode {
    pub fn new(code: &str) -> Result<Self, DomainError> {
        let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        if code.is_empty() || !code.bytes().all(allowed) {
            return Err(DomainError::InvalidText {
                kind: "ProviderCode",
            });
        }
        Ok(Self(code.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a record came from, as its provider states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    source_type: SourceType,
    provider: ProviderCode,
    delay_seconds: u32,
    as_of: OffsetDateTime,
}

impl Origin {
    /// `as_of` is when the provider last confirmed the value, not when it last
    /// changed. Simulated data is never delayed.
    pub fn new(
        source_type: SourceType,
        provider: ProviderCode,
        delay_seconds: u32,
        as_of: OffsetDateTime,
    ) -> Result<Self, DomainError> {
        if source_type.is_simulated() && delay_seconds != 0 {
            return Err(DomainError::DelayedSimulation { delay_seconds });
        }
        Ok(Self {
            source_type,
            provider,
            delay_seconds,
            as_of,
        })
    }

    pub const fn source_type(&self) -> SourceType {
        self.source_type
    }

    pub const fn provider(&self) -> &ProviderCode {
        &self.provider
    }

    pub const fn delay_seconds(&self) -> u32 {
        self.delay_seconds
    }

    pub const fn as_of(&self) -> OffsetDateTime {
        self.as_of
    }

    pub(super) fn ensure_live(&self) -> Result<(), DomainError> {
        if self.source_type.is_live() {
            return Ok(());
        }
        Err(DomainError::NotLiveData {
            source_type: self.source_type,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Freshness {
    Fresh,
    Stale,
    Unknown,
    /// The record cannot go stale: a completed candle, reference data, an execution.
    NotApplicable,
}

/// An [`Origin`] with the freshness that Bullion, not the provider, assigned to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    origin: Origin,
    freshness: Freshness,
}

impl Provenance {
    /// Live data always has a freshness, and no other data has one: exactly the source
    /// types that are not live take `NotApplicable`.
    pub fn new(origin: Origin, freshness: Freshness) -> Result<Self, DomainError> {
        if origin.source_type.is_live() == (freshness == Freshness::NotApplicable) {
            return Err(DomainError::FreshnessMismatch { freshness });
        }
        Ok(Self { origin, freshness })
    }

    /// For a record that must come from a live feed.
    pub(super) fn live(origin: Origin, freshness: Freshness) -> Result<Self, DomainError> {
        origin.ensure_live()?;
        Self::new(origin, freshness)
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    pub const fn freshness(&self) -> Freshness {
        self.freshness
    }

    pub const fn is_simulated(&self) -> bool {
        self.origin.source_type.is_simulated()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::origin;
    use super::*;

    const ALL: [(SourceType, bool, bool); 6] = [
        (SourceType::RealReference, false, false),
        (SourceType::RealHistorical, false, false),
        (SourceType::RealLive, false, true),
        (SourceType::SyntheticHistorical, true, false),
        (SourceType::SimulatedLive, true, true),
        (SourceType::PaperExecution, true, false),
    ];

    #[test]
    fn each_source_type_is_labelled_correctly() {
        for (source, simulated, live) in ALL {
            assert_eq!(source.is_simulated(), simulated, "{source:?}");
            assert_eq!(source.is_live(), live, "{source:?}");
        }
    }

    #[test]
    fn provider_codes_are_lower_case_identifiers() {
        for code in ["", "Paper", "a b", "a_b", "é"] {
            assert!(ProviderCode::new(code).is_err(), "{code:?}");
        }
        assert_eq!(
            ProviderCode::new("bullion-simulator2").unwrap().as_str(),
            "bullion-simulator2"
        );
    }

    #[test]
    fn only_real_data_can_be_delayed() {
        for (source, simulated, _) in ALL {
            let provider = ProviderCode::new("p").unwrap();
            let delayed = Origin::new(source, provider, 900, OffsetDateTime::UNIX_EPOCH);
            assert_eq!(delayed.is_err(), simulated, "{source:?}");
        }
    }

    const FRESHNESSES: [Freshness; 4] = [
        Freshness::Fresh,
        Freshness::Stale,
        Freshness::Unknown,
        Freshness::NotApplicable,
    ];

    /// All 24 combinations.
    #[test]
    fn exactly_live_data_has_a_freshness() {
        for (source, simulated, live) in ALL {
            for freshness in FRESHNESSES {
                let result = Provenance::new(origin(source), freshness);
                if live == (freshness != Freshness::NotApplicable) {
                    let provenance = result.unwrap();
                    assert_eq!(provenance.freshness(), freshness);
                    assert_eq!(provenance.is_simulated(), simulated);
                } else {
                    let refused = Err(DomainError::FreshnessMismatch { freshness });
                    assert_eq!(result, refused, "{source:?}");
                }
            }
        }
    }

    #[test]
    fn a_live_record_follows_the_same_rule_and_needs_a_live_source() {
        for (source, _, live) in ALL {
            for freshness in FRESHNESSES {
                let expected = if live {
                    Provenance::new(origin(source), freshness)
                } else {
                    Err(DomainError::NotLiveData {
                        source_type: source,
                    })
                };
                assert_eq!(Provenance::live(origin(source), freshness), expected);
            }
        }
    }
}
