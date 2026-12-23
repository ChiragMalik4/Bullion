use rust_decimal::Decimal;

use crate::rounding::divide_rounded;
use crate::{DomainError, Quantity, RoundingMode};

/// An amount of money in whole paise (ADR-0005). May be negative, for example a
/// loss or a debit.
///
/// There are no arithmetic operators, because they could overflow, and no
/// `Display`, because paise are never shown to users.
///
/// It cannot be built from a floating-point number:
///
/// ```compile_fail,E0308
/// let _ = domain::Money::from_paise(10.5);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Money(i64);

/// The result of [`Money::split_proportionally`]. The parts always add up to the
/// original amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProportionalSplit {
    pub released: Money,
    pub remaining: Money,
}

impl Money {
    pub const ZERO: Self = Self(0);

    pub const fn from_paise(paise: i64) -> Self {
        Self(paise)
    }

    pub const fn paise(self) -> i64 {
        self.0
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub fn checked_add(self, other: Self) -> Result<Self, DomainError> {
        self.0
            .checked_add(other.0)
            .map(Self)
            .ok_or(DomainError::Overflow)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, DomainError> {
        self.0
            .checked_sub(other.0)
            .map(Self)
            .ok_or(DomainError::Overflow)
    }

    pub fn checked_neg(self) -> Result<Self, DomainError> {
        self.0.checked_neg().map(Self).ok_or(DomainError::Overflow)
    }

    pub fn checked_sum(amounts: impl IntoIterator<Item = Self>) -> Result<Self, DomainError> {
        amounts.into_iter().try_fold(Self::ZERO, Self::checked_add)
    }

    /// This amount × `rate`, rounded once to whole paise.
    ///
    /// `rate` is a fraction, not a percentage: 0.001 means 0.1 %. The product is
    /// computed exactly in integers. `Decimal` multiplication is avoided because it
    /// drops digits without an error when a product has too many.
    pub fn checked_mul_rate(self, rate: Decimal, mode: RoundingMode) -> Result<Self, DomainError> {
        let product = i128::from(self.0)
            .checked_mul(rate.mantissa())
            .ok_or(DomainError::Overflow)?;
        let scale = 10_i128
            .checked_pow(rate.scale())
            .ok_or(DomainError::Overflow)?;
        i64::try_from(divide_rounded(product, scale, mode))
            .map(Self)
            .map_err(|_| DomainError::Overflow)
    }

    /// Releases the share of this amount that belongs to `part` of `whole` shares,
    /// for example the cost of the shares being sold.
    ///
    /// The released amount is rounded once. The rest is found by subtraction and is
    /// never recalculated, so no paisa is lost or created, and releasing the whole
    /// quantity leaves exactly zero.
    pub fn split_proportionally(
        self,
        part: Quantity,
        whole: Quantity,
        mode: RoundingMode,
    ) -> Result<ProportionalSplit, DomainError> {
        if self.is_negative() {
            return Err(DomainError::NegativeSplit { paise: self.0 });
        }
        if whole.is_zero() {
            return Err(DomainError::SplitOverZeroQuantity);
        }
        if part > whole {
            return Err(DomainError::QuantityExceedsHeld {
                requested: part.shares(),
                held: whole.shares(),
            });
        }
        // Two 63-bit factors: the product always fits in i128.
        let product = i128::from(self.0) * i128::from(part.shares());
        let released = i64::try_from(divide_rounded(product, i128::from(whole.shares()), mode))
            .map(Self)
            .map_err(|_| DomainError::Overflow)?;
        Ok(ProportionalSplit {
            released,
            remaining: self.checked_sub(released)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: Money = Money(i64::MAX);
    const MIN: Money = Money(i64::MIN);
    const ONE: Money = Money(1);

    fn shares(n: i64) -> Quantity {
        Quantity::new(n).unwrap()
    }

    #[test]
    fn arithmetic_is_checked() {
        assert_eq!(Money(5).checked_add(Money(-7)), Ok(Money(-2)));
        assert_eq!(Money(5).checked_sub(Money(7)), Ok(Money(-2)));
        assert_eq!(Money(5).checked_neg(), Ok(Money(-5)));
        assert_eq!(MAX.checked_add(ONE), Err(DomainError::Overflow));
        assert_eq!(MIN.checked_sub(ONE), Err(DomainError::Overflow));
        assert_eq!(MIN.checked_neg(), Err(DomainError::Overflow));
    }

    #[test]
    fn sums_are_checked() {
        assert_eq!(Money::checked_sum([]), Ok(Money::ZERO));
        assert_eq!(
            Money::checked_sum([Money(1_000), Money(500), Money(-200)]),
            Ok(Money(1_300))
        );
        assert_eq!(Money::checked_sum([MAX, ONE]), Err(DomainError::Overflow));
    }

    #[test]
    fn a_rate_is_applied_with_the_named_rounding() {
        let rate = Decimal::new(5, 1); // 0.5
        let half_of = |paise, mode| Money(paise).checked_mul_rate(rate, mode);
        assert_eq!(half_of(5, RoundingMode::HalfUp), Ok(Money(3)));
        assert_eq!(half_of(5, RoundingMode::HalfEven), Ok(Money(2)));
        assert_eq!(half_of(-5, RoundingMode::HalfUp), Ok(Money(-3)));
        assert_eq!(half_of(-5, RoundingMode::HalfEven), Ok(Money(-2)));
        assert_eq!(half_of(4, RoundingMode::HalfUp), Ok(Money(2)));
    }

    #[test]
    fn a_rate_with_many_digits_is_not_rounded_twice() {
        // The exact product is just below a tie, by one part in 10^28. An
        // intermediate rounding would turn it into a tie and then round it up.
        let just_below_half =
            Decimal::from_i128_with_scale(4_999_999_999_999_999_999_999_999_999, 28);
        assert_eq!(
            Money(1).checked_mul_rate(just_below_half, RoundingMode::HalfUp),
            Ok(Money::ZERO)
        );
    }

    #[test]
    fn a_rate_never_overflows_silently() {
        assert_eq!(
            MAX.checked_mul_rate(Decimal::TWO, RoundingMode::HalfUp),
            Err(DomainError::Overflow)
        );
        assert_eq!(
            MAX.checked_mul_rate(Decimal::MAX, RoundingMode::HalfUp),
            Err(DomainError::Overflow)
        );
        assert_eq!(
            MAX.checked_mul_rate(Decimal::ONE, RoundingMode::HalfUp),
            Ok(MAX)
        );
    }

    /// The two sales in the worked example of `API_SPECIFICATION` §5.8.3.
    #[test]
    fn split_matches_the_documented_example() {
        let split = |paise, part, whole| {
            Money(paise).split_proportionally(shares(part), shares(whole), RoundingMode::HalfEven)
        };
        let parts = |released, remaining| {
            Ok(ProportionalSplit {
                released: Money(released),
                remaining: Money(remaining),
            })
        };
        assert_eq!(split(1_530_000, 60, 150), parts(612_000, 918_000));
        assert_eq!(split(2_000, 60, 150), parts(800, 1_200));
        assert_eq!(split(1_242_000, 40, 120), parts(414_000, 828_000));
        assert_eq!(split(1_600, 40, 120), parts(533, 1_067));
    }

    #[test]
    fn split_rejects_impossible_input() {
        let split = |money: Money, part, whole| {
            money.split_proportionally(shares(part), shares(whole), RoundingMode::HalfEven)
        };
        assert_eq!(
            split(Money(-1), 1, 2),
            Err(DomainError::NegativeSplit { paise: -1 })
        );
        assert_eq!(split(ONE, 0, 0), Err(DomainError::SplitOverZeroQuantity));
        assert_eq!(
            split(ONE, 3, 2),
            Err(DomainError::QuantityExceedsHeld {
                requested: 3,
                held: 2
            })
        );
    }

    #[test]
    fn split_handles_the_largest_values() {
        let split = MAX
            .split_proportionally(shares(i64::MAX), shares(i64::MAX), RoundingMode::HalfEven)
            .unwrap();
        assert_eq!((split.released, split.remaining), (MAX, Money::ZERO));
    }
}
