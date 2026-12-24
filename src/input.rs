//! Reads the header and the rows of the input file.

use std::io::Read;
use std::str::FromStr;

use csv::{ReaderBuilder, StringRecord, Trim};
use serde::Deserialize;

use crate::error::{BadRow, FatalError};
use crate::money::{self, Money};
use crate::transaction::{Kind, Transaction};

/// One data row, valid or not.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    /// Counted from 1, without blank lines. It's csv's own count, where the header is 0.
    pub number: u64,
    /// What the row says, or why it's a bad row.
    pub content: Result<Transaction, BadRow>,
}

/// The rows of an input file, read one at a time.
pub struct Rows<R> {
    reader: csv::Reader<R>,
    header: StringRecord,
    // Reused for every row, so only one row is in memory at a time.
    record: StringRecord,
}

impl<R: Read> Rows<R> {
    /// Reads and checks the header. An empty file is fine and has no rows.
    pub fn new(input: R) -> Result<Self, FatalError> {
        let mut reader = ReaderBuilder::new()
            .flexible(true)
            .quoting(false)
            // Only the header. parse_row trims the rows, because csv would copy every one to do it.
            .trim(Trim::Headers)
            .from_reader(input);
        let header = match reader.headers() {
            Ok(header) => header.clone(),
            Err(error) if error.is_io_error() => return Err(FatalError::Read(error)),
            Err(_) => return Err(FatalError::Header),
        };
        check_header(&header)?;
        Ok(Rows {
            reader,
            header,
            record: StringRecord::new(),
        })
    }
}

/// Bad rows are items like any other. An error means the input couldn't be read any further.
impl<R: Read> Iterator for Rows<R> {
    type Item = Result<Row, FatalError>;

    fn next(&mut self) -> Option<Self::Item> {
        // csv's own count, taken before the read so that unreadable rows have a number too.
        let number = self.reader.position().record();
        let content = match self.reader.read_record(&mut self.record) {
            Ok(true) => parse_row(&self.record, &self.header),
            Ok(false) => return None,
            // The last item, because csv gives no more rows after a read error.
            Err(error) if error.is_io_error() => return Some(Err(FatalError::Read(error))),
            Err(_) => Err(BadRow::Unreadable),
        };
        Some(Ok(Row { number, content }))
    }
}

/// A row as text. Empty and missing fields are both `None`.
#[derive(Deserialize)]
struct RawRow<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<&'a str>,
    client: Option<&'a str>,
    tx: Option<&'a str>,
    amount: Option<&'a str>,
}

/// Serde would fill a wrong header with blanks, so we check the names ourselves.
fn check_header(header: &StringRecord) -> Result<(), FatalError> {
    let mut names: Vec<&str> = header.iter().collect();
    names.sort_unstable();
    // No names at all means the file is empty.
    if names.is_empty() || names == ["amount", "client", "tx", "type"] {
        Ok(())
    } else {
        Err(FatalError::Header)
    }
}

fn parse_row(record: &StringRecord, header: &StringRecord) -> Result<Transaction, BadRow> {
    // Serde would silently drop the extra fields.
    if record.len() > header.len() {
        return Err(BadRow::ExtraFields);
    }
    // This can't fail. The row is already valid text, every field is optional, and the header has
    // each column once.
    let raw: RawRow = record
        .deserialize(Some(header))
        .map_err(|_| BadRow::Unreadable)?;
    let [kind_text, client_text, tx_text, amount_text] =
        [raw.kind, raw.client, raw.tx, raw.amount].map(trim);
    // The amount is read before the ids, because problems are reported in that order (C10).
    let kind = match kind_text {
        Some("deposit") => Kind::Deposit(required_amount(amount_text)?),
        Some("withdrawal") => Kind::Withdrawal(required_amount(amount_text)?),
        Some("dispute") => Kind::Dispute,
        Some("resolve") => Kind::Resolve,
        Some("chargeback") => Kind::Chargeback,
        _ => return Err(BadRow::UnknownType),
    };
    let client = client_text.and_then(parse_id).ok_or(BadRow::BadClient)?;
    let tx = tx_text.and_then(parse_id).ok_or(BadRow::BadTx)?;
    Ok(Transaction { client, tx, kind })
}

/// Removes the spaces around a field. A field of only spaces is blank, so `None`.
fn trim(field: Option<&str>) -> Option<&str> {
    field.map(str::trim).filter(|text| !text.is_empty())
}

fn required_amount(text: Option<&str>) -> Result<Money, BadRow> {
    Money::parse_amount(text.ok_or(BadRow::MissingAmount)?)
}

/// Reads a client or tx id. Rust would accept a leading plus, so we check the digits first.
fn parse_id<T: FromStr>(text: &str) -> Option<T> {
    if money::is_digits(text) {
        text.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::transaction::{ClientId, TxId};

    const HEADER: &str = "type,client,tx,amount\n";

    fn read(input: impl AsRef<[u8]>) -> Vec<Row> {
        let rows = Rows::new(input.as_ref()).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// The row number comes first.
    fn row(number: u64, client: ClientId, tx: TxId, kind: Kind) -> Row {
        Row {
            number,
            content: Ok(Transaction { client, tx, kind }),
        }
    }

    /// The row number comes first.
    fn deposit_row(number: u64, client: ClientId, tx: TxId, amount: &str) -> Row {
        row(
            number,
            client,
            tx,
            Kind::Deposit(Money::parse_amount(amount).unwrap()),
        )
    }

    fn assert_bad_header(input: impl AsRef<[u8]>) {
        let result = Rows::new(input.as_ref());
        assert!(
            matches!(result, Err(FatalError::Header)),
            "{:?}",
            input.as_ref()
        );
    }

    /// Puts the line in the middle of a good file, after a blank line. It must be bad row 3 for
    /// this reason, and the rows around it must still be read.
    fn assert_bad_row(line: impl AsRef<[u8]>, reason: BadRow) {
        let before = format!("{HEADER}deposit,7,1,5\n\ndeposit,7,2,6\n");
        let input = [before.as_bytes(), line.as_ref(), b"\ndeposit,8,4,9\n"].concat();
        let expected = [
            deposit_row(1, 7, 1, "5"),
            deposit_row(2, 7, 2, "6"),
            Row {
                number: 3,
                content: Err(reason),
            },
            deposit_row(4, 8, 4, "9"),
        ];
        assert_eq!(
            read(input),
            expected,
            "{:?}",
            String::from_utf8_lossy(line.as_ref())
        );
    }

    // The header

    #[test]
    fn c1_a_wrong_name_is_fatal() {
        for header in [
            "type,client,tx,value",
            "Type,client,tx,amount",
            "type,client,tx,",
            "a,b,c,d",
        ] {
            assert_bad_header(format!("{header}\ndeposit,7,1,5\n"));
        }
    }

    #[test]
    fn c1_a_missing_column_is_fatal() {
        for header in ["type,client,tx", "client,tx,amount", "type"] {
            assert_bad_header(format!("{header}\ndeposit,7,1,5\n"));
        }
    }

    #[test]
    fn c1_an_extra_column_is_fatal() {
        for header in [
            "type,client,tx,amount,note",
            "type,client,tx,amount,",
            "type,type,client,tx,amount",
        ] {
            assert_bad_header(format!("{header}\ndeposit,7,1,5\n"));
        }
    }

    #[test]
    fn c1_a_column_twice_is_fatal() {
        assert_bad_header("type,client,client,amount\ndeposit,7,1,5\n");
    }

    #[test]
    fn c1_no_header_is_fatal() {
        assert_bad_header("deposit,7,1,5\ndeposit,7,2,5\n");
    }

    #[test]
    fn c1_an_unreadable_header_is_fatal() {
        assert_bad_header(b"type,client,tx,am\xffount\ndeposit,7,1,5\n");
    }

    #[test]
    fn c1_columns_can_be_in_another_order() {
        let rows = read("amount,tx,client,type\n5,1,7,deposit\n,1,7,dispute\n");
        assert_eq!(
            rows,
            [deposit_row(1, 7, 1, "5"), row(2, 7, 1, Kind::Dispute)]
        );
    }

    #[test]
    fn c7_empty_lines_before_the_header_are_skipped() {
        for blank in ["\n", "\n\n\n", "\r\n\r\n"] {
            let rows = read(format!("{blank}{HEADER}deposit,7,1,5\n"));
            assert_eq!(rows, [deposit_row(1, 7, 1, "5")]);
        }
    }

    #[test]
    fn c7_a_first_line_of_only_spaces_is_a_bad_header() {
        assert_bad_header(format!("   \n{HEADER}deposit,7,1,5\n"));
    }

    #[test]
    fn c8_a_byte_order_mark_before_the_header_is_fine() {
        for blank in ["", "\n", "\r\n"] {
            let rows = read(format!("\u{feff}{blank}{HEADER}deposit,7,1,5\n"));
            assert_eq!(rows, [deposit_row(1, 7, 1, "5")]);
        }
    }

    #[test]
    fn c8_a_byte_order_mark_split_over_two_reads_is_a_bad_header() {
        let input = format!("\u{feff}{HEADER}deposit,7,1,5\n");
        let (first, rest) = input.as_bytes().split_at(1);
        // The first read only gives the first byte, like a slow pipe can.
        let result = Rows::new(first.chain(rest));
        assert!(matches!(result, Err(FatalError::Header)));
    }

    #[test]
    fn c9_a_quoted_header_is_fatal() {
        assert_bad_header("\"type\",\"client\",\"tx\",\"amount\"\ndeposit,7,1,5\n");
    }

    #[test]
    fn o3_an_empty_file_has_no_rows() {
        for input in ["", "\n", "\n\r\n\n", HEADER, "type,client,tx,amount"] {
            assert_eq!(read(input), [], "{input:?}");
        }
    }

    // The rows

    #[test]
    fn c2_spaces_around_values_dont_matter() {
        let rows = read(" type ,client , tx,  amount\n  deposit , 7,1  ,  5.5 \ndispute, 7, 1, \n");
        assert_eq!(
            rows,
            [deposit_row(1, 7, 1, "5.5"), row(2, 7, 1, Kind::Dispute)]
        );
    }

    #[test]
    fn c2_every_kind_of_space_is_trimmed() {
        // A tab, a non-breaking space and a wide space.
        for space in ['\t', '\u{a0}', '\u{3000}'] {
            let pad = |line: &str| line.replace(',', &format!("{space},{space}"));
            let [header, row] = ["type,client,tx,amount", "deposit,7,1,5"].map(pad);
            let rows = read(format!("{space}{header}{space}\n{space}{row}{space}\n"));
            assert_eq!(rows, [deposit_row(1, 7, 1, "5")]);
            assert_bad_row(format!("deposit,7,3,{space}"), BadRow::MissingAmount);
            assert_bad_row(space.to_string(), BadRow::UnknownType);
        }
    }

    #[test]
    fn c3_the_last_comma_can_be_missing() {
        let rows = read(format!(
            "{HEADER}dispute,7,1\nresolve,7,1\nchargeback,7,1\ndispute,7,1,\n"
        ));
        let kinds = [
            Kind::Dispute,
            Kind::Resolve,
            Kind::Chargeback,
            Kind::Dispute,
        ];
        let expected: Vec<_> = (1..)
            .zip(kinds)
            .map(|(number, kind)| row(number, 7, 1, kind))
            .collect();
        assert_eq!(rows, expected);
    }

    #[test]
    fn c4_reads_every_type() {
        let rows = read(format!(
            "{HEADER}deposit,7,1,5\nwithdrawal,7,2,1.25\ndispute,7,1,\nresolve,7,1,\nchargeback,7,1,\n"
        ));
        let expected = [
            deposit_row(1, 7, 1, "5"),
            row(
                2,
                7,
                2,
                Kind::Withdrawal(Money::parse_amount("1.25").unwrap()),
            ),
            row(3, 7, 1, Kind::Dispute),
            row(4, 7, 1, Kind::Resolve),
            row(5, 7, 1, Kind::Chargeback),
        ];
        assert_eq!(rows, expected);
    }

    #[test]
    fn c5_the_largest_ids_fit() {
        let rows = read(format!(
            "{HEADER}deposit,65535,4294967295,5\ndeposit,0,0,5\n"
        ));
        assert_eq!(
            rows,
            [
                deposit_row(1, 65535, 4294967295, "5"),
                deposit_row(2, 0, 0, "5")
            ]
        );
    }

    #[test]
    fn c5_leading_zeros_are_fine() {
        let rows = read(format!("{HEADER}deposit,007,0000000000012,5\n"));
        assert_eq!(rows, [deposit_row(1, 7, 12, "5")]);
    }

    #[test]
    fn c7_blank_lines_are_skipped_and_not_counted() {
        let rows = read(format!(
            "{HEADER}\n\ndeposit,7,1,5\n\r\n\ndeposit,7,2,6\n\n"
        ));
        assert_eq!(rows, [deposit_row(1, 7, 1, "5"), deposit_row(2, 7, 2, "6")]);
    }

    #[test]
    fn c8_windows_line_endings_are_fine() {
        let rows = read("type,client,tx,amount\r\ndeposit,7,1,5\r\noops,7,2,5\r\ndispute,7,1\r\n");
        let bad = Row {
            number: 2,
            content: Err(BadRow::UnknownType),
        };
        assert_eq!(
            rows,
            [deposit_row(1, 7, 1, "5"), bad, row(3, 7, 1, Kind::Dispute)]
        );
    }

    #[test]
    fn the_last_line_doesnt_need_a_newline() {
        let good = read(format!("{HEADER}deposit,7,1,5\ndeposit,7,2,6"));
        assert_eq!(good, [deposit_row(1, 7, 1, "5"), deposit_row(2, 7, 2, "6")]);

        let short = read(format!("{HEADER}deposit,7,1,5\r\ndispute,7,1"));
        assert_eq!(
            short,
            [deposit_row(1, 7, 1, "5"), row(2, 7, 1, Kind::Dispute)]
        );

        let bad = read(format!("{HEADER}deposit,7,1,5\noops,7,2,6"));
        let oops = Row {
            number: 2,
            content: Err(BadRow::UnknownType),
        };
        assert_eq!(bad, [deposit_row(1, 7, 1, "5"), oops]);
    }

    #[test]
    fn m7_the_amount_on_a_dispute_isnt_read() {
        for amount in ["5", "abc", "-1.00000"] {
            let rows = read(format!(
                "{HEADER}dispute,7,1,{amount}\nresolve,7,1,{amount}\nchargeback,7,1,{amount}\n"
            ));
            let expected = [
                row(1, 7, 1, Kind::Dispute),
                row(2, 7, 1, Kind::Resolve),
                row(3, 7, 1, Kind::Chargeback),
            ];
            assert_eq!(rows, expected, "{amount:?}");
        }
    }

    // Bad rows, one test per reason

    #[test]
    fn c3_extra_fields() {
        for line in [
            "deposit,7,3,5,",
            "deposit,7,3,5,note",
            "dispute,7,1,,",
            ",,,,,",
        ] {
            assert_bad_row(line, BadRow::ExtraFields);
        }
    }

    #[test]
    fn c4_unknown_type() {
        for line in [
            "refund,7,3,5",
            "Deposit,7,3,5",
            "DISPUTE,7,1,",
            ",7,3,5",
            ",,,",
            "oops",
        ] {
            assert_bad_row(line, BadRow::UnknownType);
        }
    }

    #[test]
    fn c5_bad_client() {
        for client in ["", "x", "+7", "-7", "7.0", "0x7", "7 7", "65536", "٧"] {
            assert_bad_row(format!("deposit,{client},3,5"), BadRow::BadClient);
        }
        assert_bad_row("dispute", BadRow::BadClient);
    }

    #[test]
    fn c5_bad_tx() {
        for tx in ["", "x", "+3", "-3", "3.0", "0x3", "3 3", "4294967296", "٣"] {
            assert_bad_row(format!("deposit,7,{tx},5"), BadRow::BadTx);
        }
        assert_bad_row("dispute,7", BadRow::BadTx);
    }

    #[test]
    fn c6_unreadable() {
        for line in [
            b"dep\xffosit,7,3,5".as_slice(),
            b"deposit,7,3,\xc3",
            b"dispute,7,1,\xff",
        ] {
            assert_bad_row(line, BadRow::Unreadable);
        }
    }

    #[test]
    fn c7_a_line_of_only_spaces_is_a_bad_row() {
        for line in [" ", "    "] {
            assert_bad_row(line, BadRow::UnknownType);
        }
    }

    #[test]
    fn c9_quotes_arent_special() {
        assert_bad_row("\"deposit\",7,3,5", BadRow::UnknownType);
        assert_bad_row("deposit,\"7\",3,5", BadRow::BadClient);
        assert_bad_row("deposit,7,\"3\",5", BadRow::BadTx);
        assert_bad_row("deposit,7,3,\"5\"", BadRow::BadAmount);
        // Unclosed: the row after it must still be read.
        assert_bad_row("deposit,7,3,\"5", BadRow::BadAmount);
        assert_bad_row("\"deposit,7,3,5", BadRow::UnknownType);
    }

    #[test]
    fn c10_only_the_first_problem_is_reported() {
        assert_bad_row(b"refund\xff,x,y,z,extra", BadRow::Unreadable);
        assert_bad_row("refund,x,y,z,extra", BadRow::ExtraFields);
        assert_bad_row("refund,x,y,z", BadRow::UnknownType);
        assert_bad_row("deposit,x,y,z", BadRow::BadAmount);
        assert_bad_row("deposit,x,y,5", BadRow::BadClient);
        assert_bad_row("deposit,7,y,5", BadRow::BadTx);
    }

    #[test]
    fn m3_too_many_decimals() {
        assert_bad_row("deposit,7,3,1.00000", BadRow::TooManyDecimals);
        assert_bad_row("withdrawal,7,3,0.12345", BadRow::TooManyDecimals);
    }

    #[test]
    fn m4_bad_amount() {
        for amount in ["+1", ".5", "1.", "1e3", "abc", "-1"] {
            assert_bad_row(format!("deposit,7,3,{amount}"), BadRow::BadAmount);
            assert_bad_row(format!("withdrawal,7,3,{amount}"), BadRow::BadAmount);
        }
    }

    #[test]
    fn m5_zero_amount() {
        assert_bad_row("deposit,7,3,0", BadRow::ZeroAmount);
        assert_bad_row("withdrawal,7,3,0.0000", BadRow::ZeroAmount);
    }

    #[test]
    fn m6_missing_amount() {
        for line in [
            "deposit,7,3,",
            "deposit,7,3",
            "withdrawal,7,3,   ",
            "withdrawal,7,3",
        ] {
            assert_bad_row(line, BadRow::MissingAmount);
        }
    }

    #[test]
    fn m8_amount_too_large() {
        assert_bad_row("deposit,7,3,922337203685477.5808", BadRow::AmountTooLarge);
        assert_bad_row(
            "withdrawal,7,3,922337203685477.5808",
            BadRow::AmountTooLarge,
        );
    }

    // Read errors

    /// Fails with an I/O error instead of ending.
    struct Failing;

    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the disk is gone"))
        }
    }

    #[test]
    fn e1_a_read_error_in_the_header_is_fatal() {
        assert!(matches!(Rows::new(Failing), Err(FatalError::Read(_))));
        assert!(matches!(
            Rows::new(b"type,cli".chain(Failing)),
            Err(FatalError::Read(_))
        ));
    }

    #[test]
    fn e1_a_read_error_halfway_is_fatal_and_ends_the_rows() {
        let input = format!("{HEADER}deposit,7,1,5\ndeposit,7,");
        let mut rows = Rows::new(input.as_bytes().chain(Failing)).unwrap();
        assert_eq!(rows.next().unwrap().unwrap(), deposit_row(1, 7, 1, "5"));
        assert!(matches!(rows.next(), Some(Err(FatalError::Read(_)))));
        assert!(rows.next().is_none());
    }
}
