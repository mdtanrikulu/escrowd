//! Exact money, without floats.
//!
//! Every amount comes from a row of the input. So when something is wrong with one, even in the
//! math, the error is a [`BadRow`].

use std::fmt;

use crate::error::BadRow;

/// An amount of money, stored as a whole number of ten-thousandths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money(i64);

impl Money {
    /// No money.
    pub const ZERO: Money = Money(0);

    /// Reads the amount of a deposit or withdrawal. The result is always above zero.
    pub fn parse_amount(text: &str) -> Result<Money, BadRow> {
        // `1.` is wrong but `1` is fine (M4). After the match both would have empty decimals, so
        // `1.` is rejected here.
        let (whole, decimals) = match text.split_once('.') {
            Some((_, "")) => return Err(BadRow::BadAmount),
            Some(parts) => parts,
            None => (text, ""),
        };
        // is_digits accepts empty text. That is right for the decimals, but not for `.5`.
        if whole.is_empty() || !is_digits(whole) || !is_digits(decimals) {
            return Err(BadRow::BadAmount);
        }
        if decimals.len() > 4 {
            return Err(BadRow::TooManyDecimals);
        }
        // Padding to four decimals gives the ten-thousandths directly: 7.25 becomes 72500.
        // Only digits are left, so parsing can only fail on a number that is too large.
        match format!("{whole}{decimals:0<4}").parse() {
            Ok(0) => Err(BadRow::ZeroAmount),
            Ok(ten_thousandths) => Ok(Money(ten_thousandths)),
            Err(_) => Err(BadRow::AmountTooLarge),
        }
    }

    /// Adds two amounts, or fails with [`BadRow::Overflow`].
    pub fn checked_add(self, other: Money) -> Result<Money, BadRow> {
        let sum = self.0.checked_add(other.0);
        sum.map(Money).ok_or(BadRow::Overflow)
    }

    /// Subtracts an amount, or fails with [`BadRow::Overflow`]. The result can be below zero.
    pub fn checked_sub(self, other: Money) -> Result<Money, BadRow> {
        let difference = self.0.checked_sub(other.0);
        difference.map(Money).ok_or(BadRow::Overflow)
    }
}

/// Always prints four decimals, with a leading minus below zero.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let size = self.0.unsigned_abs();
        write!(f, "{sign}{}.{:04}", size / 10_000, size % 10_000)
    }
}

/// True if every character is 0 to 9. Also true for an empty text.
pub(crate) fn is_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: Money = Money(i64::MAX);
    const MIN: Money = Money(i64::MIN);
    const SMALLEST: Money = Money(1);

    fn assert_rejected(reason: BadRow, texts: &[&str]) {
        for text in texts {
            assert_eq!(Money::parse_amount(text), Err(reason), "{text:?}");
        }
    }

    #[test]
    fn m2_reads_zero_to_four_decimals() {
        let cases = [
            ("7", 70_000),
            ("7.0", 70_000),
            ("7.2", 72_000),
            ("7.25", 72_500),
            ("7.2500", 72_500),
            ("7.0025", 70_025),
            ("0.0001", 1),
            ("007.5", 75_000),
        ];
        for (text, ten_thousandths) in cases {
            assert_eq!(
                Money::parse_amount(text),
                Ok(Money(ten_thousandths)),
                "{text:?}"
            );
        }
    }

    #[test]
    fn m3_rejects_more_than_four_decimals() {
        assert_rejected(BadRow::TooManyDecimals, &["1.00000", "3.14159", "0.00001"]);
    }

    #[test]
    fn m4_rejects_anything_but_plain_digits() {
        assert_rejected(
            BadRow::BadAmount,
            &[
                "", ".", "+1", ".5", "1.", "1e3", "1.2.3", "1,5", "1 000", " 1", "0x1", "abc",
                "1.+5", "1.-5", "1.00000x", "\"1\"", "NaN", "inf", "٣", "1.٣",
            ],
        );
    }

    #[test]
    fn m5_rejects_zero_and_negative_amounts() {
        assert_rejected(BadRow::ZeroAmount, &["0", "0.0", "0.0000", "000"]);
        assert_rejected(BadRow::BadAmount, &["-1", "-0.5", "-0"]);
    }

    #[test]
    fn m8_rejects_amounts_that_dont_fit() {
        assert_eq!(Money::parse_amount("922337203685477.5807"), Ok(MAX));
        assert_rejected(
            BadRow::AmountTooLarge,
            &[
                "922337203685477.5808",
                "922337203685478",
                "99999999999999999999999999",
            ],
        );
    }

    #[test]
    fn m9_math_fails_instead_of_wrapping() {
        assert_eq!(MAX.checked_add(SMALLEST), Err(BadRow::Overflow));
        assert_eq!(MIN.checked_add(MIN), Err(BadRow::Overflow));
        assert_eq!(MIN.checked_sub(SMALLEST), Err(BadRow::Overflow));
        assert_eq!(Money::ZERO.checked_sub(MIN), Err(BadRow::Overflow));
    }

    #[test]
    fn math_is_exact_and_can_go_below_zero() {
        assert_eq!(Money(1_000).checked_add(Money(2_000)), Ok(Money(3_000)));
        assert_eq!(
            Money(20_000).checked_sub(Money(100_000)),
            Ok(Money(-80_000))
        );
    }

    #[test]
    fn o2_prints_four_decimals_and_a_leading_minus() {
        let cases = [
            (Money::ZERO, "0.0000"),
            (Money(1), "0.0001"),
            (Money(70_000), "7.0000"),
            (Money(72_500), "7.2500"),
            (Money(-5_000), "-0.5000"),
            (Money(-80_000), "-8.0000"),
        ];
        for (money, text) in cases {
            assert_eq!(money.to_string(), text);
        }
    }

    #[test]
    fn o2_prints_both_ends_of_i64() {
        assert_eq!(MAX.to_string(), "922337203685477.5807");
        assert_eq!(MIN.to_string(), "-922337203685477.5808");
    }
}
