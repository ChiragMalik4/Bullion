//! Properties that must hold for every amount, not only for chosen examples.

use domain::{DomainError, Money, Price, Quantity, RoundingMode};
use proptest::prelude::*;
use rust_decimal::{Decimal, RoundingStrategy};

fn modes() -> impl Strategy<Value = RoundingMode> {
    prop_oneof![Just(RoundingMode::HalfUp), Just(RoundingMode::HalfEven)]
}

/// Numbers of shares with part ≤ whole and whole above zero.
fn part_and_whole() -> impl Strategy<Value = (i64, i64)> {
    (1..=i64::MAX).prop_flat_map(|whole| (0..=whole, Just(whole)))
}

proptest! {
    #[test]
    fn a_split_never_loses_or_creates_a_paisa(
        paise in 0..=i64::MAX,
        (part, whole) in part_and_whole(),
        mode in modes(),
    ) {
        let (part, whole) = (Quantity::new(part).unwrap(), Quantity::new(whole).unwrap());
        let amount = Money::from_paise(paise);
        let split = amount.split_proportionally(part, whole, mode).unwrap();
        prop_assert_eq!(split.released.checked_add(split.remaining), Ok(amount));
        prop_assert!(!split.released.is_negative());
        prop_assert!(!split.remaining.is_negative());
    }

    #[test]
    fn splitting_off_everything_leaves_zero(
        paise in 0..=i64::MAX,
        shares in 1..=i64::MAX,
        mode in modes(),
    ) {
        let all = Quantity::new(shares).unwrap();
        let split = Money::from_paise(paise).split_proportionally(all, all, mode).unwrap();
        prop_assert_eq!(split.released, Money::from_paise(paise));
        prop_assert_eq!(split.remaining, Money::ZERO);
    }

    /// Selling a holding in steps releases exactly its cost, whatever the steps.
    #[test]
    fn repeated_splits_release_the_whole_amount(
        paise in 0..=1_000_000_000_000_i64,
        lots in prop::collection::vec(1..=10_000_i64, 1..20),
        mode in modes(),
    ) {
        let original = Money::from_paise(paise);
        let mut held = Quantity::new(lots.iter().sum()).unwrap();
        let mut remaining = original;
        let mut released = Vec::new();
        for lot in lots {
            let lot = Quantity::new(lot).unwrap();
            let split = remaining.split_proportionally(lot, held, mode).unwrap();
            released.push(split.released);
            remaining = split.remaining;
            held = held.checked_sub(lot).unwrap();
        }
        prop_assert_eq!(remaining, Money::ZERO);
        prop_assert_eq!(Money::checked_sum(released), Ok(original));
    }

    /// Compared with an independent implementation, in a range where it is exact.
    #[test]
    fn applying_a_rate_agrees_with_decimal(
        paise in -1_000_000_000_000_i64..=1_000_000_000_000,
        rate in -10_000_000_000_i64..=10_000_000_000,
        mode in modes(),
    ) {
        let rate = Decimal::new(rate, 8);
        let strategy = match mode {
            RoundingMode::HalfUp => RoundingStrategy::MidpointAwayFromZero,
            RoundingMode::HalfEven => RoundingStrategy::MidpointNearestEven,
        };
        let expected = (Decimal::from(paise) * rate).round_dp_with_strategy(0, strategy);
        let actual = Money::from_paise(paise).checked_mul_rate(rate, mode).unwrap();
        prop_assert_eq!(Decimal::from(actual.paise()), expected);
    }

    /// Any input gives the exact result or an error, never a wrapped value.
    #[test]
    fn overflow_is_always_reported(a in any::<i64>(), b in any::<i64>()) {
        let exact = |wide: i128| {
            i64::try_from(wide).map(Money::from_paise).map_err(|_| DomainError::Overflow)
        };
        let (x, y) = (Money::from_paise(a), Money::from_paise(b));
        prop_assert_eq!(x.checked_add(y), exact(i128::from(a) + i128::from(b)));
        prop_assert_eq!(x.checked_sub(y), exact(i128::from(a) - i128::from(b)));
        if let (Ok(price), Ok(quantity)) = (Price::from_paise(a), Quantity::new(b)) {
            prop_assert_eq!(price.checked_value(quantity), exact(i128::from(a) * i128::from(b)));
        }
    }
}
