//! One property test per invariant in INVARIANTS.md.

use escrowd::money::Money;
use proptest::prelude::*;

/// Ten-thousandths, with small amounts as likely as huge ones.
fn units() -> impl Strategy<Value = i64> {
    prop_oneof![1..=100_000i64, 1..=i64::MAX]
}

proptest! {
    #[test]
    fn i11_an_amount_survives_printing_and_parsing(units in units()) {
        let text = format!("{}.{:04}", units / 10_000, units % 10_000);
        let amount = Money::parse_amount(&text).unwrap();
        let printed = amount.to_string();
        let (_, decimals) = printed.split_once('.').unwrap();

        prop_assert_eq!(&printed, &text);
        prop_assert_eq!(decimals.len(), 4);
        prop_assert_eq!(Money::parse_amount(&printed), Ok(amount));

        let owed = Money::ZERO.checked_sub(amount).unwrap();
        prop_assert_eq!(owed.to_string(), format!("-{text}"));
    }
}
