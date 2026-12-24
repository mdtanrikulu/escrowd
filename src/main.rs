#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use escrowd::error::FatalError;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Not eprintln, because that panics if stderr is closed (E6).
            let _ = writeln!(io::stderr(), "error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), FatalError> {
    let path = input_path()?;
    let input = File::open(&path).map_err(|error| FatalError::Open(path, error))?;
    escrowd::run(input, io::stdout(), io::stderr())
}

fn input_path() -> Result<PathBuf, FatalError> {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (Some(path), None) => Ok(path.into()),
        _ => Err(FatalError::Usage),
    }
}
