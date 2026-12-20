//! #252: `--instruction-limit` halts a contract that spins inside one function body.
//!
//! Before #252 the only bound on a run was the tracer's step counter, which the call hook advances
//! once per *call boundary*. A loop that never calls anything crosses no boundary, so nothing
//! stopped it, and the store ran on a fuel budget no contract could spend. The fix is that budget:
//! the store now gets `--instruction-limit` units of engine fuel, `wasmi` charges fuel per
//! instruction and traps with `OutOfFuel` when it is spent, mid-body, and that trap rides the
//! ordinary trapped-run path — partial trace written, exit 1.
//!
//! The modules are hand-assembled, the way `tests/cli_e2e.rs` and `tests/meter_probe.rs` build
//! theirs, because the test job has no `wasm32` target and an infinite loop is four bytes of body.

use soroban_cost_profiler::tracer::{
    ExecutionTracer, ProfilerState, instantiate_module, invoke_function, parse_module,
    setup_engine, setup_mock_env,
};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use wasmi::{Store, Val};

/// The executable cargo just built for this test run.
const PROFILER: &str = env!("CARGO_BIN_EXE_soroban-cost-profiler");
/// The committed fixture `tests/cli_e2e.rs` profiles.
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/fixtures/dwarf_probe/dwarf_probe.wasm"
);

/// `(module (func (export "spin") (loop (br 0))))` — a body that never returns and never calls.
///
/// Bytes, in order: 8-byte header; type section (one `() -> ()` type); function section (function 0
/// has type 0); export section (`"spin"` = func 0); code section (one 7-byte body: no locals,
/// `loop`, `br 0`, `end`, `end`).
const SPIN: &[u8] = b"\x00\x61\x73\x6d\x01\x00\x00\x00\x01\x04\x01\x60\x00\x00\x03\x02\x01\x00\x07\x08\x01\x04spin\x00\x00\x0a\x09\x01\x07\x00\x03\x40\x0c\x00\x0b\x0b";

/// `(module (func (export "count") (param i32) (loop local.get 0 i32.const 1 i32.sub local.tee 0
/// br_if 0)))` — five wasm instructions per iteration, run as many times as the argument says.
const COUNT: &[u8] = &[
    0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, // header
    0x01, 0x05, 0x01, 0x60, 0x01, 0x7F, 0x00, // type: (i32) -> ()
    0x03, 0x02, 0x01, 0x00, // function 0 has type 0
    0x07, 0x09, 0x01, 0x05, b'c', b'o', b'u', b'n', b't', 0x00, 0x00, // export "count"
    0x0A, 0x10, 0x01, 0x0E, 0x00, // code: one 14-byte body, no locals
    0x03, 0x40, //   loop void
    0x20, 0x00, //     local.get 0
    0x41, 0x01, //     i32.const 1
    0x6B, //           i32.sub
    0x22, 0x00, //     local.tee 0
    0x0D, 0x00, //     br_if 0
    0x0B, //         end loop
    0x0B, //       end function
];

fn profiler(args: &[&str]) -> Output {
    Command::new(PROFILER)
        .args(args)
        .output()
        .expect("cargo built the profiler binary for this test run")
}

fn stderr(run: &Output) -> String {
    String::from_utf8_lossy(&run.stderr).into_owned()
}

/// Write `SPIN` into `dir` and return its path as a CLI argument.
fn spin_module(dir: &std::path::Path) -> String {
    let path = dir.join("spin.wasm");
    std::fs::write(&path, SPIN).unwrap();
    path.to_string_lossy().into_owned()
}

/// The fuel one call of `export` costs, read off the meter in the same path the CLI uses.
fn fuel_spent(bytes: &[u8], export: &str, args: &[Val], results: usize) -> u64 {
    let engine = setup_engine();
    let module = parse_module(&engine, bytes).expect("hand-assembled module compiles");
    let state = ProfilerState {
        tracer: ExecutionTracer::new(),
        host: setup_mock_env(),
        last_fuel: 0,
    };
    let mut store = Store::new(&engine, state);
    store.set_fuel(u64::MAX).unwrap();
    let instance = instantiate_module(&engine, &mut store, &module).unwrap();
    let before = store.get_fuel().unwrap();
    let mut out = vec![Val::I64(0); results];
    invoke_function(&mut store, &instance, export, args, &mut out).expect("the call finishes");
    before - store.get_fuel().unwrap()
}

/// The "done" case: the loop is stopped, exit 1, a non-empty artifact, a message naming the ceiling.
#[test]
fn a_loop_inside_one_body_is_halted_by_the_instruction_limit() {
    let dir = tempfile::tempdir().unwrap();
    let wasm = spin_module(dir.path());
    let output = dir.path().join("spin.folded");
    let output_arg = output.to_string_lossy().into_owned();

    let run = profiler(&[
        "--wasm",
        &wasm,
        "--fn",
        "spin",
        "--output",
        &output_arg,
        "--instruction-limit",
        "1000000",
    ]);

    assert_eq!(run.status.code(), Some(1), "stderr: {}", stderr(&run));
    let message = stderr(&run);
    assert!(
        message.contains("Instruction ceiling exceeded")
            && message.contains("fuel budget of 1000000 units"),
        "the halt names the ceiling and the bound that fired: {message:?}"
    );
    let artifact = std::fs::read_to_string(&output).expect("a halted run writes its trace");
    assert!(
        !artifact.is_empty(),
        "the partial trace is the artifact: {artifact:?}"
    );
    assert!(
        artifact.starts_with("wasm[0] "),
        "the frame the loop ran in carries the fuel it burned: {artifact:?}"
    );
}

/// The default limit stops the same loop too, and in bounded time: `PRD.md` §8's "rather than
/// hanging the developer's machine". The bound on the wait is loose on purpose — this is a debug
/// build on a shared CI runner — and exists so a regression to an unbounded budget fails the test
/// instead of hanging the job.
#[test]
fn the_default_limit_halts_a_runaway_loop_in_bounded_time() {
    let dir = tempfile::tempdir().unwrap();
    let wasm = spin_module(dir.path());
    let output = dir.path().join("spin.folded");
    let output_arg = output.to_string_lossy().into_owned();

    let started = Instant::now();
    let run = profiler(&["--wasm", &wasm, "--fn", "spin", "--output", &output_arg]);
    let took = started.elapsed();

    assert_eq!(run.status.code(), Some(1), "stderr: {}", stderr(&run));
    assert!(
        stderr(&run).contains("fuel budget of 100000000 units"),
        "{}",
        stderr(&run)
    );
    assert!(
        took < Duration::from_secs(120),
        "100M units of fuel took {took:?}"
    );
}

/// The two bounds the one flag sets are told apart, with one exit code. A boundary-counter halt
/// still says so in its own words (`tests/cli_e2e.rs` pins the ceiling-of-1 case), and `-vv` — the
/// notch that shows the engine's own breadcrumbs — adds the trap code behind the fuel case.
#[test]
fn verbose_names_the_engine_trap_behind_a_fuel_halt() {
    let dir = tempfile::tempdir().unwrap();
    let wasm = spin_module(dir.path());
    let output = dir.path().join("spin.folded");
    let output_arg = output.to_string_lossy().into_owned();

    let run = profiler(&[
        "--wasm",
        &wasm,
        "--fn",
        "spin",
        "--output",
        &output_arg,
        "--instruction-limit",
        "1000",
        "-vv",
    ]);

    assert_eq!(run.status.code(), Some(1));
    assert!(
        stderr(&run).contains("OutOfFuel"),
        "`-vv` shows the trap code the engine stopped on: {}",
        stderr(&run)
    );
}

/// The measurement behind `FUEL_PER_INSTRUCTION`, pinned: fuel is not one unit per wasm opcode
/// uniformly. A five-instruction loop iteration costs 6 units — read as the difference between 2,000
/// and 1,000 iterations, so the call's fixed cost cancels — and the committed fixture's
/// `caller_of_heavy` costs 2,502. If `wasmi` reprices its fuel, these move, and the README's
/// figures and the `--instruction-limit` help move with them.
#[test]
fn fuel_per_instruction_is_measured_on_a_counted_loop_and_the_fixture() {
    let thousand = fuel_spent(COUNT, "count", &[Val::I32(1000)], 0);
    let two_thousand = fuel_spent(COUNT, "count", &[Val::I32(2000)], 0);
    assert_eq!(
        two_thousand - thousand,
        6 * 1000,
        "a five-instruction iteration costs 6 units ({thousand} vs {two_thousand})"
    );

    let fixture = std::fs::read(FIXTURE).unwrap();
    assert_eq!(fuel_spent(&fixture, "caller_of_heavy", &[], 1), 2502);
}

/// A budget the user can type but the meter cannot hold is saturated, not wrapped: the largest
/// legal limit gives the largest budget, and a finished run stays finished.
#[test]
fn the_largest_legal_limit_still_lets_a_run_finish() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("max.folded");
    let output_arg = output.to_string_lossy().into_owned();

    let run = profiler(&[
        "--wasm",
        FIXTURE,
        "--fn",
        "caller_of_heavy",
        "--output",
        &output_arg,
        "--instruction-limit",
        &u64::MAX.to_string(),
    ]);

    assert_eq!(run.status.code(), Some(0), "stderr: {}", stderr(&run));
}
