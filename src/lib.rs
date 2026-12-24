//! A payments engine: reads transactions from a CSV and works out the client accounts.
//!
//! Ids like (E5) in comments, and test names like `e5_`, point to RULES.md.

#![forbid(unsafe_code)]

pub mod account;
pub mod engine;
pub mod error;
pub mod input;
pub mod money;
pub mod transaction;

use std::io::{self, Read, Write};

use crate::engine::Engine;
use crate::error::FatalError;
use crate::input::{Row, Rows};

/// Reads the whole input, then writes the accounts to `output`. Bad rows are reported on `errors`.
pub fn run(input: impl Read, output: impl Write, mut errors: impl Write) -> Result<(), FatalError> {
    let mut engine = Engine::new();
    let mut bad_rows: u64 = 0;
    for row in Rows::new(input)? {
        let Row { number, content } = row?;
        // An ignored row is Ok too. It gets no message, so nobody looks at its reason here (E4).
        if let Err(bad_row) = content.and_then(|transaction| engine.apply(transaction)) {
            bad_rows += 1;
            // The result matters more than the messages, so a failed write is fine (E6).
            let _ = writeln!(errors, "row {number}: {bad_row}");
        }
    }

    match write_accounts(output, &engine) {
        Ok(()) => {}
        // The reader has seen enough, like `head`. That's no error, and needs no summary (E5).
        Err(error) if is_closed_pipe(&error) => return Ok(()),
        Err(error) => return Err(FatalError::Write(error)),
    }

    if bad_rows > 0 {
        let _ = writeln!(errors, "bad rows skipped: {bad_rows}");
    }
    Ok(())
}

fn write_accounts(output: impl Write, engine: &Engine) -> csv::Result<()> {
    let mut writer = csv::Writer::from_writer(output);
    writer.write_record(["client", "available", "held", "total", "locked"])?;
    for (client, account) in engine.accounts() {
        writer.write_record([
            client.to_string(),
            account.available().to_string(),
            account.held().to_string(),
            account.total().to_string(),
            account.is_locked().to_string(),
        ])?;
    }
    // A short result is still in the buffer, so this is where its write errors show up.
    writer.flush()?;
    Ok(())
}

fn is_closed_pipe(error: &csv::Error) -> bool {
    match error.kind() {
        csv::ErrorKind::Io(error) => error.kind() == io::ErrorKind::BrokenPipe,
        _ => false,
    }
}
