//! The central data-mode policy (`ARCHITECTURE` §7.5): real and simulated market data are
//! never mixed. No adapter checks this, and no setting overrides it.

use crate::DataKind;

/// The kind of market data that this installation works with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarketDataMode {
    Simulated,
    Real,
}

impl MarketDataMode {
    const fn data_kind(self) -> DataKind {
        match self {
            Self::Simulated => DataKind::Simulated,
            Self::Real => DataKind::Real,
        }
    }
}

/// The two sources of market data. The instrument provider supplies no prices, and paper
/// execution and the virtual account are always simulated, so the policy ignores them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feed {
    Historical,
    Live,
}

/// Everything the policy looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataSources {
    pub mode: MarketDataMode,
    /// What the historical provider declares; `None` if it is set to `none`.
    pub historical: Option<DataKind>,
    /// What the live provider declares; `None` if it is set to `none`.
    pub live: Option<DataKind>,
    /// The mode in which the database was created; `None` if it is not recorded.
    pub recorded: Option<MarketDataMode>,
}

/// Why a combination may not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataModeViolation {
    /// Both feeds are switched off.
    NoMarketData,
    /// A feed is switched off although the mode is not real.
    FeedOffInSimulatedMode(Feed),
    /// The feed supplies the other kind of data than the mode asks for.
    WrongKind(Feed, DataKind),
    /// The database belongs to the other mode.
    OtherDatabaseMode(MarketDataMode),
}

/// Decides whether the market-data sources may run together. Returns every reason against
/// it, never an empty list.
pub fn check_data_mode(sources: DataSources) -> Result<(), Vec<DataModeViolation>> {
    let DataSources {
        mode,
        historical,
        live,
        recorded,
    } = sources;
    let mut violations = Vec::new();
    if historical.is_none() && live.is_none() {
        violations.push(DataModeViolation::NoMarketData);
    } else {
        for (feed, kind) in [(Feed::Historical, historical), (Feed::Live, live)] {
            match kind {
                Some(kind) if kind == mode.data_kind() => {}
                Some(kind) => violations.push(DataModeViolation::WrongKind(feed, kind)),
                None if mode == MarketDataMode::Real => {}
                None => violations.push(DataModeViolation::FeedOffInSimulatedMode(feed)),
            }
        }
    }
    if let Some(other) = recorded.filter(|recorded| *recorded != mode) {
        violations.push(DataModeViolation::OtherDatabaseMode(other));
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DataModeViolation::{FeedOffInSimulatedMode, NoMarketData, OtherDatabaseMode, WrongKind};
    use Feed::{Historical, Live};

    const S: Option<DataKind> = Some(DataKind::Simulated);
    const R: Option<DataKind> = Some(DataKind::Real);
    const NONE: Option<DataKind> = None;
    const SIMULATED: MarketDataMode = MarketDataMode::Simulated;
    const REAL: MarketDataMode = MarketDataMode::Real;

    const HISTORICAL_IS_SIMULATED: DataModeViolation = WrongKind(Historical, DataKind::Simulated);
    const HISTORICAL_IS_REAL: DataModeViolation = WrongKind(Historical, DataKind::Real);
    const LIVE_IS_SIMULATED: DataModeViolation = WrongKind(Live, DataKind::Simulated);
    const LIVE_IS_REAL: DataModeViolation = WrongKind(Live, DataKind::Real);
    const HISTORICAL_OFF: DataModeViolation = FeedOffInSimulatedMode(Historical);
    const LIVE_OFF: DataModeViolation = FeedOffInSimulatedMode(Live);

    /// One row of the table: historical, live, and the reasons against the pair in
    /// simulated and in real mode. No reason means that it is allowed.
    type Row = (
        Option<DataKind>,
        Option<DataKind>,
        &'static [DataModeViolation],
        &'static [DataModeViolation],
    );

    /// The table of `ARCHITECTURE` §7.5 in the same order, written by hand. Change it only
    /// together with that table, which needs the owner's approval.
    const TABLE: [Row; 9] = [
        (S, S, &[], &[HISTORICAL_IS_SIMULATED, LIVE_IS_SIMULATED]),
        (R, R, &[HISTORICAL_IS_REAL, LIVE_IS_REAL], &[]),
        (R, NONE, &[HISTORICAL_IS_REAL, LIVE_OFF], &[]),
        (NONE, R, &[HISTORICAL_OFF, LIVE_IS_REAL], &[]),
        (R, S, &[HISTORICAL_IS_REAL], &[LIVE_IS_SIMULATED]),
        (S, R, &[LIVE_IS_REAL], &[HISTORICAL_IS_SIMULATED]),
        (NONE, NONE, &[NoMarketData], &[NoMarketData]),
        (NONE, S, &[HISTORICAL_OFF], &[LIVE_IS_SIMULATED]),
        (S, NONE, &[LIVE_OFF], &[HISTORICAL_IS_SIMULATED]),
    ];

    fn violations(
        mode: MarketDataMode,
        historical: Option<DataKind>,
        live: Option<DataKind>,
        recorded: Option<MarketDataMode>,
    ) -> Vec<DataModeViolation> {
        let result = check_data_mode(DataSources {
            mode,
            historical,
            live,
            recorded,
        });
        match result {
            Ok(()) => Vec::new(),
            Err(violations) => {
                assert!(!violations.is_empty(), "refused without a reason");
                violations
            }
        }
    }

    #[test]
    fn every_row_of_the_architecture_table_holds_in_both_modes() {
        for (historical, live, in_simulated, in_real) in TABLE {
            let found = |mode| violations(mode, historical, live, None);
            assert_eq!(found(SIMULATED), in_simulated, "{historical:?}, {live:?}");
            assert_eq!(found(REAL), in_real, "{historical:?}, {live:?}");
        }
    }

    /// Mode, feeds and recorded mode in every combination. The allowed ones are listed by
    /// hand; everything else must be refused.
    #[test]
    fn exactly_eight_of_all_54_combinations_are_allowed() {
        let allowed = [
            (SIMULATED, S, S, None),
            (SIMULATED, S, S, Some(SIMULATED)),
            (REAL, R, R, None),
            (REAL, R, R, Some(REAL)),
            (REAL, R, NONE, None),
            (REAL, R, NONE, Some(REAL)),
            (REAL, NONE, R, None),
            (REAL, NONE, R, Some(REAL)),
        ];
        let (mut checked, mut accepted) = (0, Vec::new());
        for mode in [SIMULATED, REAL] {
            for historical in [S, R, NONE] {
                for live in [S, R, NONE] {
                    for recorded in [None, Some(SIMULATED), Some(REAL)] {
                        checked += 1;
                        if violations(mode, historical, live, recorded).is_empty() {
                            accepted.push((mode, historical, live, recorded));
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 54);
        assert_eq!(accepted.len(), allowed.len());
        for combination in allowed {
            assert!(accepted.contains(&combination), "{combination:?}");
        }
    }

    /// The database adds its own reason and hides none of the others.
    #[test]
    fn a_database_of_the_other_mode_is_refused_in_every_row() {
        for (historical, live, in_simulated, in_real) in TABLE {
            for (mode, other, row) in [(SIMULATED, REAL, in_simulated), (REAL, SIMULATED, in_real)]
            {
                let mut expected = row.to_vec();
                assert_eq!(violations(mode, historical, live, Some(mode)), expected);
                expected.push(OtherDatabaseMode(other));
                assert_eq!(violations(mode, historical, live, Some(other)), expected);
            }
        }
    }
}
