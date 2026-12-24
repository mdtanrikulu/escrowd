//! Runs the real binary over every folder in tests/fixtures and compares the accounts.
//!
//! Every expected.csv is worked out by hand from RULES.md, never copied from the program. Spacing
//! and row order don't matter here. The order has its own test in cli.rs (O4).

use std::fs;
use std::path::Path;
use std::process::Command;

/// The header, then the rows in a fixed order, all without spaces.
fn normalize(accounts: &str) -> Vec<String> {
    let mut lines: Vec<_> = accounts.lines().map(|line| line.replace(' ', "")).collect();
    if let Some((_header, rows)) = lines.split_first_mut() {
        rows.sort();
    }
    lines
}

#[test]
fn every_fixture_gives_its_expected_accounts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let entries = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let mut folders: Vec<_> = entries.filter(|path| path.is_dir()).collect();
    folders.sort();
    assert!(!folders.is_empty(), "no fixtures found");

    // Runs all of them before failing, so one run shows every wrong fixture.
    let mut wrong = 0;
    for folder in &folders {
        let expected = fs::read_to_string(folder.join("expected.csv")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_escrowd"))
            .arg(folder.join("input.csv"))
            .output()
            .unwrap();
        let actual = String::from_utf8(output.stdout).unwrap();
        if !output.status.success() || normalize(&actual) != normalize(&expected) {
            wrong += 1;
            let name = folder.file_name().unwrap();
            println!(
                "{name:?}, {}\nexpected:\n{expected}actual:\n{actual}",
                output.status
            );
        }
    }
    println!("{} fixtures, {wrong} wrong", folders.len());
    assert_eq!(wrong, 0);
}
