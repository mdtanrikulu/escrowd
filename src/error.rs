//! What can go wrong.

use std::path::PathBuf;
use std::{fmt, io};

/// Stops the run.
#[derive(Debug)]
pub enum FatalError {
    /// There wasn't exactly one argument.
    Usage,
    /// The input file couldn't be opened.
    Open(PathBuf, io::Error),
    /// The header isn't exactly the four column names.
    Header,
    /// The input couldn't be read.
    Read(csv::Error),
    /// The output couldn't be written.
    Write(csv::Error),
}

impl fmt::Display for FatalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FatalError::Usage => write!(f, "expected exactly one argument, the input file"),
            // Printed with quotes and escapes, so a strange file name still fits on one line.
            FatalError::Open(path, error) => write!(f, "can't open {path:?}: {error}"),
            FatalError::Header => write!(f, "the header must be type, client, tx and amount"),
            FatalError::Read(error) => write!(f, "can't read the input: {error}"),
            FatalError::Write(error) => write!(f, "can't write the output: {error}"),
        }
    }
}

/// Why a row is bad. It's skipped whole and gets a message on stderr (E4).
///
/// A valid row that just can't apply isn't bad but ignored, see [`Reason`](crate::engine::Reason).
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
    /// The tx id belongs to a deposit or withdrawal that already went through.
    DuplicateTx,
    /// The row would push a balance past what an i64 can hold.
    Overflow,
}

impl fmt::Display for BadRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BadRow::Unreadable => "not valid text",
            BadRow::ExtraFields => "too many fields",
            BadRow::UnknownType => "unknown type",
            BadRow::BadClient => "bad client id",
            BadRow::BadTx => "bad tx id",
            BadRow::MissingAmount => "missing amount",
            BadRow::BadAmount => "bad amount",
            BadRow::TooManyDecimals => "more than four decimals",
            BadRow::ZeroAmount => "amount is zero",
            BadRow::AmountTooLarge => "amount is too large",
            BadRow::DuplicateTx => "tx id already used",
            BadRow::Overflow => "balance out of range",
        })
    }
}
