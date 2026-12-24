use crate::DomainError;

/// The level of an index in hundredths of a point, always above zero.
///
/// Points are not money, so this is not interchangeable with a price:
///
/// ```compile_fail,E0308
/// # use domain::{IndexValue, Price};
/// fn pay(_price: Price) {}
/// pay(IndexValue::from_hundredths(2_500_000).unwrap());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IndexValue(i64);

impl IndexValue {
    pub const fn from_hundredths(hundredths: i64) -> Result<Self, DomainError> {
        if hundredths <= 0 {
            return Err(DomainError::InvalidIndexValue { hundredths });
        }
        Ok(Self(hundredths))
    }

    pub const fn hundredths(self) -> i64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn must_be_above_zero() {
        for hundredths in [0, -1] {
            assert_eq!(
                IndexValue::from_hundredths(hundredths),
                Err(DomainError::InvalidIndexValue { hundredths })
            );
        }
        assert_eq!(
            IndexValue::from_hundredths(1).map(IndexValue::hundredths),
            Ok(1)
        );
    }
}
