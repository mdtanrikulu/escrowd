//! Writes a large random input file to stdout, for measuring time and memory.
//!
//!     cargo run --release --example generate -- 10000000 > big.csv
//!
//! The same number of rows always gives the same file. Every row is valid.

#![forbid(unsafe_code)]

use std::error::Error;
use std::io::{self, BufWriter, Write};

/// A small random number generator (xorshift). Good enough for test data, and needs no crate.
struct Random(u64);

impl Random {
    /// A number from 0 up to, but not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // Always below `limit`, so it fits a usize again.
        (self.0 % limit as u64) as usize
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let rows = std::env::args().nth(1).ok_or("expected a number of rows")?;
    let rows: u32 = rows.parse()?;

    let mut random = Random(1);
    let mut deposits = Vec::new();
    let mut open_disputes = Vec::new();
    let mut output = BufWriter::new(io::stdout().lock());
    writeln!(output, "type,client,tx,amount")?;

    // Of 1,000 rows, about 20 open a dispute, 11 resolve one and 1 charges one back.
    for row in 1..=rows {
        let roll = random.below(1_000);
        if roll < 20 && !deposits.is_empty() {
            let (client, tx) = deposits[random.below(deposits.len())];
            open_disputes.push((client, tx));
            writeln!(output, "dispute,{client},{tx},")?;
        } else if roll < 32 && !open_disputes.is_empty() {
            let (client, tx) = open_disputes.swap_remove(random.below(open_disputes.len()));
            let kind = if roll < 31 { "resolve" } else { "chargeback" };
            writeln!(output, "{kind},{client},{tx},")?;
        } else {
            let client = random.below(65_536);
            // Mixes up the order. An odd factor never gives the same u32 twice.
            let tx = row.wrapping_mul(2_654_435_761);
            let kind = if roll < 650 { "deposit" } else { "withdrawal" };
            let (whole, decimals) = (random.below(1_000), 1 + random.below(9_999));
            writeln!(output, "{kind},{client},{tx},{whole}.{decimals:04}")?;
            if kind == "deposit" {
                deposits.push((client, tx));
            }
        }
    }
    output.flush()?;
    Ok(())
}
