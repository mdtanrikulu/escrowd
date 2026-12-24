//! What can go wrong.

/// Why a row was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadRow {
    /// The amount isn't digits, optionally followed by a point and more digits.
    BadAmount,
    /// The amount has more than four decimals.
    TooManyDecimals,
    /// The amount is zero.
    ZeroAmount,
    /// The amount doesn't fit in an i64 of ten-thousandths.
    AmountTooLarge,
    /// The row would push a balance past what an i64 can hold.
    Overflow,
}
