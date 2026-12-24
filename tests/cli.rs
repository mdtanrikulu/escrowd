//! Runs the real binary, for the rules a fixture can't show: exit codes, stderr, a missing file,
//! a closed stdout and the row order.

use std::fs;
use std::io::{self, BufRead, BufReader, PipeWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use escrowd::error::FatalError;

const INPUT_HEADER: &str = "type,client,tx,amount\n";
const OUTPUT_HEADER: &str = "client,available,held,total,locked\n";

fn escrowd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_escrowd"))
}

/// Writes an input file. Every test needs its own name, because tests run at the same time.
fn file(name: &str, content: impl AsRef<[u8]>) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, content).unwrap();
    path
}

/// Checks the exit code, all of stdout and all of stderr.
fn assert_output(output: &Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(String::from_utf8_lossy(&output.stderr), stderr, "stderr");
    assert_eq!(String::from_utf8_lossy(&output.stdout), stdout, "stdout");
    assert_eq!(output.status.code(), Some(code), "exit code");
}

fn assert_run(command: &mut Command, code: i32, stdout: &str, stderr: &str) {
    assert_output(&command.output().unwrap(), code, stdout, stderr);
}

/// A pipe that nobody reads from any more.
fn closed_pipe() -> PipeWriter {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    writer
}

// Fatal errors

#[test]
fn e1_anything_but_one_argument_is_fatal() {
    let input = file("e1_arguments.csv", INPUT_HEADER);
    let message = "error: expected exactly one argument, the input file\n";
    assert_run(&mut escrowd(), 1, "", message);
    assert_run(escrowd().arg(&input).arg(&input), 1, "", message);
}

#[test]
fn e1_a_missing_file_is_fatal() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e1_not_there.csv");
    let message = format!("error: can't open {path:?}: No such file or directory (os error 2)\n");
    assert_run(escrowd().arg(&path), 1, "", &message);
}

#[test]
fn e1_a_bad_header_is_fatal() {
    let input = file("e1_header.csv", "deposit,7,1,5\ndeposit,7,2,5\n");
    let message = "error: the header must be type, client, tx and amount\n";
    assert_run(escrowd().arg(input), 1, "", message);
}

#[test]
fn e1_a_read_error_is_fatal() {
    // A folder can be opened like a file, but not read.
    let message = "error: can't read the input: Is a directory (os error 21)\n";
    assert_run(escrowd().arg(env!("CARGO_TARGET_TMPDIR")), 1, "", message);
}

/// Only on Linux, because macOS has no `/dev/full`.
#[cfg(target_os = "linux")]
#[test]
fn e1_a_full_disk_is_fatal_and_prints_no_summary() {
    let input = file(
        "e1_full.csv",
        format!("{INPUT_HEADER}oops\ndeposit,7,1,5\n"),
    );
    let full = fs::File::options().write(true).open("/dev/full").unwrap();
    let message = "row 1: unknown type\n\
                   error: can't write the output: No space left on device (os error 28)\n";
    assert_run(escrowd().arg(input).stdout(full), 1, "", message);
}

/// No ordinary file fails halfway, so this calls `run` with a reader that does. The binary passes
/// its stdout and stderr to the same function.
#[test]
fn e2_a_read_error_halfway_prints_nothing_on_stdout() {
    struct Failing;
    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the disk is gone"))
        }
    }
    let input = format!("{INPUT_HEADER}deposit,7,1,5\noops\ndeposit,7,");
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let result = escrowd::run(input.as_bytes().chain(Failing), &mut stdout, &mut stderr);

    assert_eq!(String::from_utf8(stdout).unwrap(), "");
    assert_eq!(String::from_utf8(stderr).unwrap(), "row 2: unknown type\n");
    let error = result.unwrap_err();
    assert!(matches!(error, FatalError::Read(_)));
    assert_eq!(error.to_string(), "can't read the input: the disk is gone");
}

// Runs that finish

#[test]
fn e3_skipped_rows_still_exit_0() {
    let input = file("e3.csv", format!("{INPUT_HEADER}oops\nrefund,7,1,5\n"));
    let stderr = "row 1: unknown type\nrow 2: unknown type\nbad rows skipped: 2\n";
    assert_run(escrowd().arg(input), 0, OUTPUT_HEADER, stderr);
}

#[test]
fn e4_every_bad_row_gets_its_number_and_reason_and_a_count_comes_last() {
    let mut rows = format!("{INPUT_HEADER}deposit,7,1,5\n\n").into_bytes();
    rows.extend(b"dep\xffosit,7,2,5\n");
    rows.extend(
        b"deposit,7,2,5,extra\n\
          refund,7,2,5\n\
          deposit,x,2,5\n\
          deposit,7,x,5\n\
          deposit,7,2,\n\
          deposit,7,2,1e3\n\
          deposit,7,2,1.00000\n\
          deposit,7,2,0\n\
          deposit,7,2,922337203685477.5808\n\
          deposit,7,1,5\n\
          deposit,7,2,922337203685477.5807\n\
          withdrawal,7,3,1\n",
    );
    let stderr = "row 2: not valid text\n\
                  row 3: too many fields\n\
                  row 4: unknown type\n\
                  row 5: bad client id\n\
                  row 6: bad tx id\n\
                  row 7: missing amount\n\
                  row 8: bad amount\n\
                  row 9: more than four decimals\n\
                  row 10: amount is zero\n\
                  row 11: amount is too large\n\
                  row 12: tx id already used\n\
                  row 13: balance out of range\n\
                  bad rows skipped: 12\n";
    let stdout = format!("{OUTPUT_HEADER}7,4.0000,0.0000,4.0000,false\n");
    assert_run(
        escrowd().arg(file("e4_reasons.csv", rows)),
        0,
        &stdout,
        stderr,
    );
}

#[test]
fn e4_row_numbers_stay_right_after_an_unreadable_row() {
    let folder = "tests/fixtures/C6_unreadable_row_in_the_middle";
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    let stdout = fs::read_to_string(folder.join("expected.csv")).unwrap();
    let stderr = "row 3: not valid text\nrow 5: unknown type\nbad rows skipped: 2\n";
    assert_run(escrowd().arg(folder.join("input.csv")), 0, &stdout, stderr);
}

#[test]
fn e4_a_clean_run_prints_nothing_on_stderr_even_with_ignored_rows() {
    let rows = "deposit,7,1,5\nwithdrawal,7,2,50\ndispute,7,9,\ndispute,8,1,\nresolve,7,1,\n";
    let input = file("e4_clean.csv", format!("{INPUT_HEADER}{rows}"));
    let stdout = format!(
        "{OUTPUT_HEADER}\
         7,5.0000,0.0000,5.0000,false\n\
         8,0.0000,0.0000,0.0000,false\n"
    );
    assert_run(escrowd().arg(input), 0, &stdout, "");
}

// Closed stdout

/// Reads the first line of stdout and then closes it, like `head -n 1`.
///
/// There is one account per possible client, which is far more output than a pipe can hold. So the
/// binary is still writing when stdout closes.
fn close_stdout_after_one_line(name: &str, first_row: &str) -> Output {
    let deposits = (0..=u16::MAX).map(|client| format!("deposit,{client},{client},5\n"));
    let rows: String = deposits.collect();
    let input = file(name, format!("{INPUT_HEADER}{first_row}{rows}"));
    let mut child = escrowd()
        .arg(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, OUTPUT_HEADER);
    drop(stdout);

    child.wait_with_output().unwrap()
}

#[test]
fn e5_stdout_closed_halfway_exits_0_without_a_message() {
    let output = close_stdout_after_one_line("e5_halfway.csv", "");
    assert_output(&output, 0, "", "");
}

#[test]
fn e5_stdout_closed_halfway_prints_no_summary() {
    let output = close_stdout_after_one_line("e5_bad_row.csv", "oops\n");
    assert_output(&output, 0, "", "row 1: unknown type\n");
}

#[test]
fn e5_stdout_closed_from_the_start_exits_0_without_a_message() {
    let input = file("e5_start.csv", format!("{INPUT_HEADER}deposit,7,1,5\n"));
    assert_run(escrowd().arg(input).stdout(closed_pipe()), 0, "", "");
}

// Closed stderr. There is nothing to check on stderr itself, because nobody can read it.

#[test]
fn e6_bad_rows_with_stderr_closed_still_give_the_result() {
    let input = file(
        "e6_bad_row.csv",
        format!("{INPUT_HEADER}oops\ndeposit,7,1,5\n"),
    );
    let stdout = format!("{OUTPUT_HEADER}7,5.0000,0.0000,5.0000,false\n");
    assert_run(escrowd().arg(input).stderr(closed_pipe()), 0, &stdout, "");
}

#[test]
fn e6_a_fatal_error_with_stderr_closed_still_exits_1() {
    assert_run(escrowd().stderr(closed_pipe()), 1, "", "");
}

// Stdout that isn't open for writing

#[test]
fn e8_stdout_not_open_for_writing_still_exits_0() {
    let input = file("e8.csv", format!("{INPUT_HEADER}oops\ndeposit,7,1,5\n"));
    let stderr = "row 1: unknown type\nbad rows skipped: 1\n";
    let read_only = fs::File::open("/dev/null").unwrap();
    assert_run(escrowd().arg(&input).stdout(read_only), 0, "", stderr);

    // `>&-` closes stdout before the program starts.
    let script = r#""$0" "$1" >&-"#;
    let mut shell = Command::new("sh");
    shell.args(["-c", script, env!("CARGO_BIN_EXE_escrowd")]);
    assert_run(shell.arg(&input), 0, "", stderr);
}

// Out of memory

/// Only on Linux, because `ulimit -v` doesn't work the same everywhere.
#[cfg(target_os = "linux")]
#[test]
fn e7_out_of_memory_prints_nothing_on_stdout() {
    // About 100 MB of memory for one good deposit and then a line that never ends.
    let script = r#"
        ulimit -c 0
        ulimit -v 100000
        { printf 'type,client,tx,amount\ndeposit,7,1,5\n'; cat /dev/zero; } | "$0" /dev/stdin
    "#;
    let output = Command::new("sh")
        .args(["-c", script, env!("CARGO_BIN_EXE_escrowd")])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("memory allocation"), "stderr: {stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(!output.status.success());
}

// Output

#[test]
fn o3_an_empty_file_prints_only_the_header() {
    for (name, content) in [
        ("o3_empty.csv", ""),
        ("o3_blank_lines.csv", "\n\r\n\n"),
        ("o3_header.csv", INPUT_HEADER),
        ("o3_header_without_newline.csv", "type,client,tx,amount"),
    ] {
        assert_run(escrowd().arg(file(name, content)), 0, OUTPUT_HEADER, "");
    }
}

#[test]
fn o4_rows_are_sorted_by_client_and_two_runs_are_the_same() {
    let rows = "deposit,300,1,1\ndeposit,2,2,2\ndeposit,41,3,3\ndeposit,1000,4,4\n";
    let input = file("o4.csv", format!("{INPUT_HEADER}{rows}"));
    let stdout = format!(
        "{OUTPUT_HEADER}\
         2,2.0000,0.0000,2.0000,false\n\
         41,3.0000,0.0000,3.0000,false\n\
         300,1.0000,0.0000,1.0000,false\n\
         1000,4.0000,0.0000,4.0000,false\n"
    );
    for _ in 0..2 {
        assert_run(escrowd().arg(&input), 0, &stdout, "");
    }
}
