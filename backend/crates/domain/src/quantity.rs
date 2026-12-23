use crate::DomainError;

/// A whole number of shares, zero or more.
///
/// Zero is allowed because a holding that was sold completely has a quantity of
/// zero. Rules that need at least one share, such as placing an order, check it
/// where they apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(i64);

impl Quantity {
    pub const ZERO: Self = Self(0);

    pub const fn new(shares: i64) -> Result<Self, DomainError> {
        if shares < 0 {
            return Err(DomainError::InvalidQuantity { shares });
        }
        Ok(Self(shares))
    }

    pub const fn shares(self) -> i64 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn checked_add(self, other: Self) -> Result<Self, DomainError> {
        self.0
            .checked_add(other.0)
            .map(Self)
            .ok_or(DomainError::Overflow)
    }

    /// Fails if `other` is larger than `self`; a quantity never becomes negative.
    pub fn checked_sub(self, other: Self) -> Result<Self, DomainError> {
        if other > self {
            return Err(DomainError::QuantityExceedsHeld {
                requested: other.0,
                held: self.0,
            });
        }
        Ok(Self(self.0 - other.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_negative_quantities() {
        assert_eq!(
            Quantity::new(-1),
            Err(DomainError::InvalidQuantity { shares: -1 })
        );
        assert_eq!(Quantity::new(0), Ok(Quantity::ZERO));
        assert_eq!(Quantity::new(i64::MAX).map(Quantity::shares), Ok(i64::MAX));
    }

    #[test]
    fn addition_and_subtraction_are_checked() {
        let (two, three) = (Quantity(2), Quantity(3));
        assert_eq!(two.checked_add(three), Ok(Quantity(5)));
        assert_eq!(three.checked_sub(two), Ok(Quantity(1)));
        assert_eq!(three.checked_sub(three), Ok(Quantity::ZERO));
        assert_eq!(
            two.checked_sub(three),
            Err(DomainError::QuantityExceedsHeld {
                requested: 3,
                held: 2
            })
        );
        assert_eq!(
            Quantity(i64::MAX).checked_add(Quantity(1)),
            Err(DomainError::Overflow)
        );
    }
}
