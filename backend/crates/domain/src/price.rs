use crate::{DomainError, Money, Quantity};

/// The price of one share in whole paise, always above zero (ADR-0005).
///
/// A price is not an amount of money: it becomes one only when multiplied by a
/// quantity.
///
/// ```compile_fail,E0308
/// # use domain::{Money, Price};
/// let price = Price::from_paise(10_000).unwrap();
/// let _ = Money::ZERO.checked_add(price);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Price(i64);

impl Price {
    pub const fn from_paise(paise: i64) -> Result<Self, DomainError> {
        if paise <= 0 {
            return Err(DomainError::InvalidPrice { paise });
        }
        Ok(Self(paise))
    }

    pub const fn paise(self) -> i64 {
        self.0
    }

    /// Price × quantity. Exact: nothing is rounded.
    pub fn checked_value(self, quantity: Quantity) -> Result<Money, DomainError> {
        self.0
            .checked_mul(quantity.shares())
            .map(Money::from_paise)
            .ok_or(DomainError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn must_be_above_zero() {
        for paise in [0, -1, i64::MIN] {
            assert_eq!(
                Price::from_paise(paise),
                Err(DomainError::InvalidPrice { paise })
            );
        }
        assert_eq!(Price::from_paise(1).map(Price::paise), Ok(1));
    }

    #[test]
    fn value_is_exact_and_checked() {
        let price = Price::from_paise(245_005).unwrap();
        let value = |shares| price.checked_value(Quantity::new(shares).unwrap());
        assert_eq!(value(10), Ok(Money::from_paise(2_450_050)));
        assert_eq!(value(0), Ok(Money::ZERO));
        assert_eq!(value(i64::MAX), Err(DomainError::Overflow));
    }
}
