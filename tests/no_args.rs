use std::process::Command;

#[test]
fn no_arguments_exits_one_with_error_on_stderr_only() {
    let output = Command::new(env!("CARGO_BIN_EXE_soroban-cost-profiler"))
        .output()
        .expect("run profiler binary");
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.is_empty(), "stdout was: {stdout}");
    assert!(stderr.starts_with("error: "), "stderr was: {stderr}");
}
