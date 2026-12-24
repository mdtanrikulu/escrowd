//! What can go wrong.

/// Stops the run.
#[derive(Debug)]
pub enum FatalError {
    /// The header isn't exactly the four column names.
    Header,
    /// The input couldn't be read.
    Read(csv::Error),
}

/// Why a row was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadRow {
    /// The row isn't valid text.
    Unreadable,
    /// The row has more fields than the header.
    ExtraFields,
    /// The type isn't one of the five we know, in lowercase.
    UnknownType,
    /// The client isn't plain digits that fit a u16.
    BadClient,
    /// The tx id isn't plain digits that fit a u32.
    BadTx,
    /// A deposit or withdrawal has no amount.
    MissingAmount,
    /// The amount isn't digits, optionally followed by a point and more digits.
    BadAmount,
    /// The amount has more than four decimals.
    TooManyDecimals,
    /// The amount is zero.
    ZeroAmount,
    /// The amount doesn't fit in an i64 of ten-thousandths.
    AmountTooLarge,
    /// The tx id belongs to a deposit that already went through.
    DuplicateTx,
    /// The row would push a balance past what an i64 can hold.
    Overflow,
}
