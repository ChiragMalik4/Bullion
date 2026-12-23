use std::cmp::Ordering;

/// How a result that falls between two whole paise becomes one of them.
///
/// Every operation that can round takes a mode, so no rounding is silent. The
/// points at which rounding is allowed are listed in `DATABASE_DESIGN` §2.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoundingMode {
    /// To the nearest; ties move away from zero. 2.5 becomes 3 and -2.5 becomes -3.
    HalfUp,
    /// To the nearest; ties go to the even neighbour. 2.5 becomes 2 and 3.5 becomes 4.
    HalfEven,
}

/// Divides exactly in integers and rounds once.
///
/// `denominator` must be above zero; both callers guarantee it.
pub(crate) fn divide_rounded(numerator: i128, denominator: i128, mode: RoundingMode) -> i128 {
    debug_assert!(denominator > 0);
    let quotient = numerator / denominator;
    // The absolute remainder is below 2^127, so doubling it fits in u128.
    let twice_remainder = (numerator % denominator).unsigned_abs() * 2;
    let away_from_zero = match twice_remainder.cmp(&denominator.unsigned_abs()) {
        Ordering::Less => false,
        Ordering::Greater => true,
        Ordering::Equal => match mode {
            RoundingMode::HalfUp => true,
            RoundingMode::HalfEven => quotient % 2 != 0,
        },
    };
    if away_from_zero {
        quotient + numerator.signum()
    } else {
        quotient
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_follow_the_mode() {
        // (numerator, half up, half even), all divided by 2
        let cases = [
            (1, 1, 0),
            (3, 2, 2),
            (5, 3, 2),
            (7, 4, 4),
            (-1, -1, 0),
            (-3, -2, -2),
            (-5, -3, -2),
        ];
        for (n, half_up, half_even) in cases {
            assert_eq!(divide_rounded(n, 2, RoundingMode::HalfUp), half_up, "{n}/2");
            assert_eq!(
                divide_rounded(n, 2, RoundingMode::HalfEven),
                half_even,
                "{n}/2"
            );
        }
    }

    #[test]
    fn values_that_are_not_ties_go_to_the_nearest() {
        for mode in [RoundingMode::HalfUp, RoundingMode::HalfEven] {
            assert_eq!(divide_rounded(4, 3, mode), 1);
            assert_eq!(divide_rounded(5, 3, mode), 2);
            assert_eq!(divide_rounded(-4, 3, mode), -1);
            assert_eq!(divide_rounded(-5, 3, mode), -2);
            assert_eq!(divide_rounded(6, 3, mode), 2);
            assert_eq!(divide_rounded(0, 3, mode), 0);
        }
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        for mode in [RoundingMode::HalfUp, RoundingMode::HalfEven] {
            assert_eq!(divide_rounded(i128::MAX, 1, mode), i128::MAX);
            assert_eq!(divide_rounded(i128::MIN, 1, mode), i128::MIN);
            assert_eq!(divide_rounded(i128::MAX - 1, i128::MAX, mode), 1);
        }
    }
}
