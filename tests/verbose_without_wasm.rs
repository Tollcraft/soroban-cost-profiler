//! #376: `--verbose` without `--wasm` — the verbosity flag must not carry a run past the missing
//! contract.
//!
//! The issue names `init_logging` as the function under test, but this command line never reaches
//! it. `--wasm` is `required = true` on `Cli` (`src/main.rs:110`), so `Cli::try_parse` refuses it
//! and `main`'s `Err` arm prints clap's message and exits with `clap_exit_code`
//! (`src/main.rs:960-967`) before `init_logging(&cli)` runs on line 972. What this pins is the
//! result a user meets, seen from outside the process: asking for more output does not turn a
//! refused invocation into a run, the exit code is `1`, the refusal is an `error:` line on stderr,
//! and stdout stays empty.

use std::process::Command;

#[test]
fn verbose_without_wasm_exits_one_with_error_on_stderr_only() {
    let output = Command::new(env!("CARGO_BIN_EXE_soroban-cost-profiler"))
        .arg("--verbose")
        .output()
        .expect("run profiler binary");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "stderr was: {stderr}");
    assert_eq!(stdout, "", "stdout must stay empty");
    assert!(
        stderr
            .lines()
            .next()
            .is_some_and(|line| line.starts_with("error: ")),
        "stderr must open with an `error: ` line, was: {stderr}"
    );
    assert!(
        stderr.contains("--wasm"),
        "the refusal must name the missing flag, was: {stderr}"
    );
    // clap's own wording, so the refusal is known to come from argument parsing. `profile` has a
    // second guard for a missing `--wasm` (`src/main.rs:744-749`) that also exits `1` with an
    // `error:` line; without this check, dropping `required = true` would leave the test green.
    assert!(
        stderr.contains("the following required arguments were not provided"),
        "the refusal must be clap's, before any stage runs, was: {stderr}"
    );
}
