use rust_decimal::Decimal;

use crate::{ChargeScheduleVersion, DomainError, Money};

/// The seven separately recorded charges on a trade (OQ-021).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChargeComponent {
    Brokerage,
    /// Securities transaction tax.
    Stt,
    ExchangeTransaction,
    SebiTurnover,
    StampDuty,
    Gst,
    /// Depository participant charge.
    Dp,
}

impl ChargeComponent {
    pub const ALL: [Self; 7] = [
        Self::Brokerage,
        Self::Stt,
        Self::ExchangeTransaction,
        Self::SebiTurnover,
        Self::StampDuty,
        Self::Gst,
        Self::Dp,
    ];
}

/// What a rate was applied to. A flat charge has none.
///
/// Neither part is ever negative. Both can be zero: a component that does not apply has
/// a zero rate. The fields are private, so a [`ChargeBreakdown`] cannot contain a basis
/// that was not checked:
///
/// ```compile_fail,E0451
/// # use domain::{ChargeBasis, Money};
/// let base = Money::from_paise(-1);
/// let _ = ChargeBasis { base, rate: rust_decimal::Decimal::ZERO };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChargeBasis {
    base: Money,
    rate: Decimal,
}

impl ChargeBasis {
    /// `rate` is a fraction, not a percentage.
    pub fn new(base: Money, rate: Decimal) -> Result<Self, DomainError> {
        if base.is_negative() {
            return Err(DomainError::NegativeAmount {
                paise: base.paise(),
            });
        }
        if rate < Decimal::ZERO {
            return Err(DomainError::NegativeRate { rate });
        }
        Ok(Self { base, rate })
    }

    pub const fn base(&self) -> Money {
        self.base
    }

    pub const fn rate(&self) -> Decimal {
        self.rate
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChargeLine {
    pub component: ChargeComponent,
    pub amount: Money,
    pub basis: Option<ChargeBasis>,
}

/// All seven charges of one trade, zeros included, and the schedule they came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeBreakdown {
    schedule_version: ChargeScheduleVersion,
    lines: [ChargeLine; 7],
    total: Money,
}

impl ChargeBreakdown {
    /// Each component must appear exactly once, and no amount may be negative.
    pub fn new(
        schedule_version: ChargeScheduleVersion,
        lines: [ChargeLine; 7],
    ) -> Result<Self, DomainError> {
        for component in ChargeComponent::ALL {
            if !lines.iter().any(|line| line.component == component) {
                return Err(DomainError::MissingCharge { component });
            }
        }
        if let Some(line) = lines.iter().find(|line| line.amount.is_negative()) {
            return Err(DomainError::NegativeAmount {
                paise: line.amount.paise(),
            });
        }
        let total = Money::checked_sum(lines.iter().map(|line| line.amount))?;
        Ok(Self {
            schedule_version,
            lines,
            total,
        })
    }

    pub const fn schedule_version(&self) -> &ChargeScheduleVersion {
        &self.schedule_version
    }

    pub const fn lines(&self) -> &[ChargeLine; 7] {
        &self.lines
    }

    pub const fn total(&self) -> Money {
        self.total
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn breakdown(amounts: [i64; 7]) -> Result<ChargeBreakdown, DomainError> {
        let mut index = 0;
        let lines = ChargeComponent::ALL.map(|component| {
            let amount = Money::from_paise(amounts[index]);
            index += 1;
            ChargeLine {
                component,
                amount,
                basis: None,
            }
        });
        ChargeBreakdown::new(ChargeScheduleVersion::new("test-1")?, lines)
    }

    #[test]
    fn the_total_is_the_sum_of_all_seven() {
        let charges = breakdown([1, 20, 300, 4_000, 50_000, 600_000, 0]).unwrap();
        assert_eq!(charges.total(), Money::from_paise(654_321));
    }

    #[test]
    fn every_component_appears_exactly_once() {
        let valid = *breakdown([0; 7]).unwrap().lines();
        for (index, component) in ChargeComponent::ALL.into_iter().enumerate() {
            // Repeating a neighbour leaves this component out.
            let mut lines = valid;
            lines[index] = valid[(index + 1) % 7];
            assert_eq!(
                ChargeBreakdown::new(ChargeScheduleVersion::new("test-1").unwrap(), lines),
                Err(DomainError::MissingCharge { component })
            );
        }
    }

    #[test]
    fn amounts_are_not_negative_and_the_sum_is_checked() {
        assert_eq!(
            breakdown([0, 0, 0, -1, 0, 0, 0]),
            Err(DomainError::NegativeAmount { paise: -1 })
        );
        assert_eq!(
            breakdown([i64::MAX, 1, 0, 0, 0, 0, 0]),
            Err(DomainError::Overflow)
        );
    }

    #[test]
    fn a_basis_is_never_negative_but_may_be_zero() {
        let basis = |paise, rate| ChargeBasis::new(Money::from_paise(paise), Decimal::new(rate, 3));
        for (paise, rate) in [(672_000, 1), (672_000, 0), (0, 1), (0, 0)] {
            let valid = basis(paise, rate).unwrap();
            assert_eq!(valid.base(), Money::from_paise(paise));
            assert_eq!(valid.rate(), Decimal::new(rate, 3));
        }
        for rate in [-1, 0, 1] {
            assert_eq!(
                basis(-1, rate),
                Err(DomainError::NegativeAmount { paise: -1 })
            );
        }
        for paise in [0, 1] {
            let rate = Decimal::new(-1, 3);
            assert_eq!(basis(paise, -1), Err(DomainError::NegativeRate { rate }));
        }
    }

    #[test]
    fn a_breakdown_keeps_the_basis_of_each_charge() {
        let mut lines = *breakdown([0; 7]).unwrap().lines();
        let basis = ChargeBasis::new(Money::from_paise(672_000), Decimal::new(1, 3));
        lines[1].basis = Some(basis.unwrap());
        let version = ChargeScheduleVersion::new("test-1").unwrap();
        let charges = ChargeBreakdown::new(version, lines).unwrap();
        assert_eq!(charges.lines(), &lines);
    }
}
