//! Pins what csv 1.4.0 does with line numbers and quotes, because we work around both.
//! If a newer version changes this, these tests fail and we can look again.

use csv::ReaderBuilder;

/// Why bad rows are reported by row number (E4).
#[test]
fn line_number_can_be_wrong_but_row_number_is_right() {
    // name, input, the line "oops" is really on, the line csv reports
    let cases = [
        (
            "unix endings",
            "type,client,tx,amount\ndeposit,7,1,5\noops,7,2,5\n",
            3,
            3,
        ),
        (
            "windows endings",
            "type,client,tx,amount\r\ndeposit,7,1,5\r\noops,7,2,5\r\n",
            3,
            2,
        ),
        (
            "two blank lines",
            "type,client,tx,amount\ndeposit,7,1,5\n\n\noops,7,2,5\n",
            5,
            3,
        ),
    ];
    for (name, input, real_line, csv_line) in cases {
        let mut reader = ReaderBuilder::new().from_reader(input.as_bytes());
        let mut rows = reader.records().map(Result::unwrap);
        let bad = rows.find(|row| &row[0] == "oops").unwrap();
        let position = bad.position().unwrap();
        println!(
            "{name}: real line {real_line}, csv line {}, csv row {}",
            position.line(),
            position.record()
        );
        assert_eq!(position.line(), csv_line);
        assert_eq!(position.record(), 2);
    }
}

/// Why quoting is off (C9).
#[test]
fn unclosed_quote_eats_the_rest_unless_quoting_is_off() {
    let input = "type,client,tx,amount\n\
                 deposit,7,1,5\n\
                 deposit,7,2,\"6\n\
                 deposit,8,3,7\n\
                 withdrawal,8,4,1\n";
    for (quoting, expected) in [(true, 2), (false, 4)] {
        let mut reader = ReaderBuilder::new()
            .quoting(quoting)
            .from_reader(input.as_bytes());
        let rows: Vec<_> = reader.records().map(Result::unwrap).collect();
        println!(
            "quoting {quoting}: {} of 4 rows, amount in row 2 is {:?}",
            rows.len(),
            &rows[1][3]
        );
        assert_eq!(rows.len(), expected);
    }
}
