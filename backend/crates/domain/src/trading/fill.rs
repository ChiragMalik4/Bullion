use time::OffsetDateTime;

use crate::{DomainError, Price, Quantity};

/// The execution of an order at one price. Always for at least one share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    price: Price,
    quantity: Quantity,
    executed_at: OffsetDateTime,
}

impl Fill {
    pub fn new(
        price: Price,
        quantity: Quantity,
        executed_at: OffsetDateTime,
    ) -> Result<Self, DomainError> {
        if quantity.is_zero() {
            return Err(DomainError::EmptyFill);
        }
        Ok(Self {
            price,
            quantity,
            executed_at,
        })
    }

    pub const fn price(&self) -> Price {
        self.price
    }

    pub const fn quantity(&self) -> Quantity {
        self.quantity
    }

    pub const fn executed_at(&self) -> OffsetDateTime {
        self.executed_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::test_support::{price, quantity};

    #[test]
    fn has_at_least_one_share() {
        let fill = |shares| Fill::new(price(100), quantity(shares), OffsetDateTime::UNIX_EPOCH);
        assert_eq!(fill(0), Err(DomainError::EmptyFill));
        assert_eq!(fill(1).unwrap().quantity(), quantity(1));
    }
}
