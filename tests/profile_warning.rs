use std::process::Command;

#[test]
fn profile_run_warns_on_stderr_only_for_no_debug_fixture() {
    let wasm = format!(
        "{}/fixtures/dwarf_probe/dwarf_probe_no_debug.wasm",
        env!("CARGO_MANIFEST_DIR")
    );
    let dir = tempfile::tempdir().expect("temp directory");
    let output = dir.path().join("profile.folded");
    let result = Command::new(env!("CARGO_BIN_EXE_soroban-cost-profiler"))
        .args([
            "--wasm",
            &wasm,
            "--fn",
            "caller_of_heavy",
            "--output",
            output.to_str().unwrap(),
        ])
        .output()
        .expect("run profiler binary");
    assert!(
        result.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    let stdout = String::from_utf8_lossy(&result.stdout);
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("warning:"))
        .collect();
    assert_eq!(warnings.len(), 1, "stderr was: {stderr}");
    assert!(!stdout.lines().any(|line| line.starts_with("warning:")));
}
