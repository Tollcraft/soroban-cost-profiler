//! #278: host-frame cost measured against a real `soroban-env-host` budget.
//!
//! `setup_mock_env()` in `src/tracer.rs` returns `Host::default()`. That is enough for pure
//! computation, but it does not prove that `record_host_call`/`record_host_return` produce
//! nonzero, realistic deltas when the host actually charges its budget. This file runs a
//! hand-assembled export through the real host bindings and folds its trace with the profiler's
//! own aggregator.
//!
//! The host is built from `fixtures/state/ledger.json` with
//! `state::host_from_snapshot` — a real `Host::with_storage_and_budget(.., Budget::default())` with
//! ledger info installed, not `Host::default()`. The protocol constraint is the same one `--state`
//! enforces: the snapshot's `protocol_version` must match the linked host's protocol (28 here).
//!
//! The export is `vec_round_trip`, which calls four host functions through the real linker —
//! `vec_new` (`v._`), `obj_from_u64` (`i._`), `vec_push_back` (`v.6`) and `vec_len` (`v.3`).
//! Every call lands under the single `host[0]` frame beneath `wasm[0]`, because `wasmi` 2.0's call
//! hook reports no program counter. The measured totals below are pinned with an explicit
//! tolerance band rather than an exact equality, because the cost tables belong to the linked
//! `soroban-env-host` version (#262 owns protocol parity).

use soroban_cost_profiler::aggregator::ProfileAggregator;
use soroban_cost_profiler::formatter::OutputFormatter;
use soroban_cost_profiler::models::{CallStackNode, Metric};
use soroban_cost_profiler::source_map::SourceMapper;
use soroban_cost_profiler::state;
use soroban_cost_profiler::tracer::{
    ExecutionTracer, ProfilerState, instantiate_module, invoke_function, parse_module, setup_engine,
};
use std::path::Path;
use wasmi::{Store, Val as WasmVal};

/// `fixtures/state/ledger.json`: a protocol-28 ledger snapshot, the same fixture `--state` tests use.
const LEDGER_STATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/state/ledger.json");

/// Hand-assembled contract importing four Soroban host functions and calling each once:
/// `vec_len(vec_push_back(vec_new(), obj_from_u64(7)))`.
///
/// Duplicated from `src/host.rs`'s tests because an integration test target cannot reach another
/// target's private items; the bytes are test data, not logic.
const VEC_ROUND_TRIP: &[u8] = &[
    0x00, 0x61, 0x73, 0x6D, // \0asm
    0x01, 0x00, 0x00, 0x00, // version
    // ---- section 1: three function types, all i64 words ----
    0x01, //   id: type
    0x10, //   payload length (16)
    0x03, //   three types
    0x60, 0x00, 0x01, 0x7E, //     () -> i64                     (vec_new)
    0x60, 0x01, 0x7E, 0x01, 0x7E, //     (i64) -> i64             (obj_from_u64, vec_len)
    0x60, 0x02, 0x7E, 0x7E, 0x01, 0x7E, //     (i64, i64) -> i64  (vec_push_back)
    // ---- section 2: the four host imports, indices 0 through 3 ----
    0x02, //   id: import
    0x19, //   payload length (25)
    0x04, //   four imports
    0x01, b'v', 0x01, b'_', 0x00, 0x00, //   "v"."_" -> type 0, func 0
    0x01, b'i', 0x01, b'_', 0x00, 0x01, //   "i"."_" -> type 1, func 1
    0x01, b'v', 0x01, b'6', 0x00, 0x02, //   "v"."6" -> type 2, func 2
    0x01, b'v', 0x01, b'3', 0x00, 0x01, //   "v"."3" -> type 1, func 3
    // ---- section 3: the contract's own function, index 4 ----
    0x03, //   id: function
    0x02, //   payload length
    0x01, //   one function
    0x00, //     type 0: () -> i64
    // ---- section 7: its export name ----
    0x07, //   id: export
    0x12, //   payload length (18)
    0x01, //   one export
    0x0E, b'v', b'e', b'c', b'_', b'r', b'o', b'u', b'n', b'd', b'_', b't', b'r', b'i', b'p', 0x00,
    0x04, //   func index 4
    // ---- section 10: the body ----
    0x0A, //   id: code
    0x0E, //   payload length (14)
    0x01, //   one body
    0x0C, //   body length (12)
    0x00, //   no locals
    0x10, 0x00, //   call 0  vec_new
    0x42, 0x07, //   i64.const 7
    0x10, 0x01, //   call 1  obj_from_u64(7)
    0x10, 0x02, //   call 2  vec_push_back(vec, u64obj)
    0x10, 0x03, //   call 3  vec_len(vec')
    0x0B, //   end
];

/// Run `vec_round_trip` against a real host budget built from the ledger snapshot and fold the
/// trace through the profiler's aggregator.
fn run_against_real_budget() -> CallStackNode {
    let snapshot = state::read_snapshot(Path::new(LEDGER_STATE))
        .expect("fixtures/state/ledger.json must parse as a snapshot");
    let host = state::host_from_snapshot(snapshot, Path::new(LEDGER_STATE))
        .expect("the snapshot's protocol must match the linked host");

    let engine = setup_engine();
    let module = parse_module(&engine, VEC_ROUND_TRIP).expect("the hand-assembled module compiles");
    let state = ProfilerState {
        tracer: ExecutionTracer::new().with_sample_rate(1),
        host,
        last_fuel: 0,
    };
    let mut store = Store::new(&engine, state);
    store
        .set_fuel(u64::MAX)
        .expect("setup_engine() enables fuel metering");
    let instance = instantiate_module(&engine, &mut store, &module)
        .expect("the module instantiates against the real host linker");

    let mut results = [WasmVal::I64(0)];
    invoke_function(&mut store, &instance, "vec_round_trip", &[], &mut results)
        .expect("vec_round_trip runs against the real host");

    let events = store.into_data().tracer.flush_trace();
    let mut aggregator = ProfileAggregator::new();
    aggregator.aggregate(events, &SourceMapper::unmapped())
}

/// Host CPU instructions measured for `vec_round_trip` against `soroban-env-host` 28.0.2.
const MEASURED_HOST_CPU: u64 = 2329;
/// Host memory bytes measured for `vec_round_trip` against `soroban-env-host` 28.0.2.
const MEASURED_HOST_MEM: u64 = 264;

/// The host functions `vec_new`, `obj_from_u64`, `vec_push_back` and `vec_len` charge the real
/// host budget, and their CPU and memory deltas are nonzero and land on the `host[0]` frame
/// beneath `wasm[0]`.
#[test]
fn host_cpu_and_memory_deltas_are_nonzero_on_the_host_frame() {
    let tree = run_against_real_budget();

    // The frame the host calls land under: `wasm[0]` is the traced export, and every host call
    // it makes is a child named `host[0]` (the hook reports pc = 0 for all of them).
    assert_eq!(tree.frame.function_name, "wasm[0]");
    let host = tree
        .children
        .get("host[0]")
        .expect("the host frame is a child of the wasm frame");

    // Measured against soroban-env-host 28.0.2 on 2026-12-20: host cpu = 2329, memory = 264
    // for the four calls below. The ±10% band records that measurement as a tolerance instead of
    // an exact equality, so a future cost-table bump (#262) does not fail on arithmetic while a
    // regression to zero still does.
    assert!(
        (MEASURED_HOST_CPU * 9 / 10..=MEASURED_HOST_CPU * 11 / 10).contains(&host.exclusive_cpu),
        "host CPU delta must be near the recorded {MEASURED_HOST_CPU}, got {}",
        host.exclusive_cpu
    );
    assert!(
        (MEASURED_HOST_MEM * 9 / 10..=MEASURED_HOST_MEM * 11 / 10).contains(&host.exclusive_mem),
        "host memory delta must be near the recorded {MEASURED_HOST_MEM}, got {}",
        host.exclusive_mem
    );
    assert!(
        host.exclusive_cpu > 0 && host.exclusive_mem > 0,
        "both host deltas are nonzero"
    );
    assert_eq!(
        host.exclusive_hostcalls, 4,
        "four host calls (vec_new, obj_from_u64, vec_push_back, vec_len) share host[0]"
    );

    // The measured totals are also visible in the folded artifact: one host frame line under
    // the export root.
    let folded = OutputFormatter::to_collapsed_stack(&tree, &Metric::Cpu);
    let stacks = OutputFormatter::parse_folded(&folded).expect("folded output parses");
    assert_eq!(
        stacks.get("wasm[0];host[0]"),
        Some(&host.exclusive_cpu),
        "the host frame carries the measured CPU total: {folded:?}"
    );
}
