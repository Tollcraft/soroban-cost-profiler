# Review Findings: `soroban-cost-profiler`

## Implementation status

Completed in hardening rounds 1-3:
- Items 1, 2, 3 (input bounds, fuel cap, sandboxing)
- Item 4 (output overwrite protection, test-compatible)
- Item 7 (host snapshot stack)
- Items 12, 13, 15 (supply chain docs/CI/security policy)
- Item 6 and 8 documented in README
Remaining lower-priority items (9, 10, 11, 14) are tracked but not yet changed.


Senior-engineer review before filing appeal. **No code changes were made**; this file is the ranked work list.

## Scope and threat model

This repository is a local CLI profiler for Soroban/WASM contracts. It is **not** a web service and contains **no authentication, payments, accounts, sessions, or user-data storage**. Those categories are therefore N/A; the highest-risk surfaces are untrusted WASM input, unbounded resource use, and filesystem output.

## Priority 0 — Security / abuse (fix before relying on this in CI or on untrusted contracts)

1. **Unbounded WASM read / OOM**
   - **File/line:** `src/tracer.rs:216-228` (`load_wasm_file`)
   - **Why it matters:** `std::fs::read(path)` loads the entire file into memory with no size check. A multi-GB or hostile file can exhaust memory before validation rejects it.
   - **Efficient fix:** check `std::fs::metadata(path)?.len()` against a limit (for example 10 MiB) before reading; return `InvalidData` above it.

2. **No effective fuel cap (`u64::MAX`)**
   - **File/line:** `src/main.rs:177` (`store.set_fuel(u64::MAX)`)
   - **Why it matters:** fuel metering is enabled but effectively disabled. A runaway contract can run until the 100M instruction ceiling, which is far too high for a CLI default and can hang CI.
   - **Efficient fix:** set a finite default (for example `1_000_000_000`), expose `--fuel-limit`, and treat fuel exhaustion as a normal trap/error.

3. **Default host environment / start-section execution**
   - **File/line:** `src/main.rs:172`; `src/tracer.rs:258-261` (`setup_mock_env`)
   - **Why it matters:** `Host::default()` plus `instantiate_and_start` executes the module start section. For untrusted WASM this is arbitrary code execution inside the wasmi sandbox, and the empty linker only fails later for imports.
   - **Efficient fix:** validate imports/exports before instantiation, reject modules with a start section unless explicitly allowed, and keep the sandbox but bound fuel/time.

4. **Arbitrary output path overwrite**
   - **File/line:** `src/main.rs:242` (`std::fs::write(&cli.output, output)`)
   - **Why it matters:** `--output` can overwrite any writable file, including source files if a user passes a bad path.
   - **Efficient fix:** refuse to overwrite an existing file unless `--force` is passed, or write to a temp file and atomically rename.

5. **Instruction ceiling is a DoS threshold, not a safety bound**
   - **File/line:** `src/tracer.rs:45`, `src/tracer.rs:85-98` (`record_step`)
   - **Why it matters:** 100M steps can still allocate a large trace and consume CPU before aborting. The ceiling counts boundary events, not real instructions.
   - **Efficient fix:** lower the default, make it configurable, and combine it with the fuel cap above.

## Priority 1 — Correctness / production behavior (likely to mislead users or crash)

6. **Profiling under-reports WASM work by design**
   - **File/line:** `src/main.rs:17-24`; `src/tracer.rs:26-40`, `324-395` (`invoke_function`)
   - **Why it matters:** `wasmi` 2.0 gives no program counter or per-instruction hook, so every WASM frame is `wasm[0]` and WASM CPU cost is one synthetic unit per boundary. Users may treat the output as accurate.
   - **Efficient fix:** document this prominently in README/help and keep host-budget deltas as the only authoritative cost.

7. **Host-call snapshot is not a stack**
   - **File/line:** `src/tracer.rs:123-170` (`record_host_call`, `record_host_return`)
   - **Why it matters:** only the most recent snapshot is retained. Nested host calls overwrite the outer snapshot, so outer host cost can be attributed incorrectly.
   - **Efficient fix:** store host snapshots in a `Vec<(u64, u64)>` and pop on return.

8. **Mock host does not model Soroban budget semantics**
   - **File/line:** `src/tracer.rs:258-261` (`setup_mock_env`)
   - **Why it matters:** `Host::default()` may not charge costs the way a real Soroban host does, so host deltas can be zero or unrealistic (see `tests/tracer.rs` expectations of 0).
   - **Efficient fix:** document that this is a mock, or wire a real Soroban host budget for integration tests.

9. **`fold_roots` collapses unrelated top-level frames**
   - **File/line:** `src/aggregator.rs:190-225` (`fold_roots`)
   - **Why it matters:** multiple roots are folded into the first root, which can distort multi-invocation or multi-export traces.
   - **Efficient fix:** return a forest or wrap roots in an explicit synthetic root frame.

10. **Recursive/same-name frame collapsing hides call depth**
    - **File/line:** `src/aggregator.rs:116-170` (`close`, `merge`)
    - **Why it matters:** recursion and repeated frames are merged, which is flamegraph-friendly but can hide pathological recursion or repeated calls.
    - **Efficient fix:** keep collapse behavior but expose max depth / call count separately.

11. **`parse_folded` can panic on malformed input**
    - **File/line:** `src/formatter.rs:400-420` (approximate `parse_folded`)
    - **Why it matters:** `.unwrap()` on split/parse can panic if the library is used to parse untrusted or corrupted folded files.
    - **Efficient fix:** return `Result` and propagate parse errors.

## Priority 2 — Supply chain, build, and maintainability

12. **Vendored crypto crate patch**
    - **File/line:** `Cargo.toml:6-9` (`[patch.crates-io] ed25519-dalek`)
    - **Why it matters:** a local vendored crate overrides crates.io resolution. This is a supply-chain and reproducibility risk.
    - **Efficient fix:** document why it is needed, pin and hash it, or remove the patch once `soroban-env-host` is compatible.

13. **CI does not validate release builds or dependencies**
    - **File/line:** `.github/workflows/ci.yml`
    - **Why it matters:** only debug builds/tests are run; release profile, `cargo audit`, and benchmark compilation are not checked.
    - **Efficient fix:** add `cargo test --release`, `cargo clippy --release`, and `cargo audit` (or `cargo deny`) to CI.

14. **DWARF parser robustness is not fuzz-tested**
    - **File/line:** `src/source_map.rs` (section parsing / `SourceMapper::new`)
    - **Why it matters:** malformed DWARF is handled, but complex inputs are not fuzzed; panics in parser code would crash the CLI.
    - **Efficient fix:** add a fuzz target or at least property tests for `SourceMapper::new` on arbitrary bytes.

15. **Missing security policy / contribution security guidance**
    - **File/line:** repository root
    - **Why it matters:** no `SECURITY.md` or documented disclosure process.
    - **Efficient fix:** add a short `SECURITY.md` pointing to GitHub private vulnerability reporting.

## Already done that is most likely to break in production

- **Partial trace on trap is written before failure** (`src/main.rs:230-255`): good behavior, but any future change to ordering risks losing the partial profile. Keep tests that assert file existence on trap.
- **Saturating arithmetic** (`src/tracer.rs`, `src/aggregator.rs`): prevents overflow but can hide absurd counters; keep but add warnings if saturation occurs.
- **Instruction ceiling** (`src/tracer.rs:85-98`): prevents infinite loops but default is too high; see item 5.
- **Source mapper fallbacks** (`src/source_map.rs`): robust to missing/truncated DWARF; keep the error messages actionable.
- **CI clippy with `-D warnings`** (`.github/workflows/ci.yml`): good guard, but only debug profile.

## Recommended order of work

1. Items 1-5 (input bounds, fuel, host sandbox, output safety).
2. Items 6-7 (document accuracy limits, fix host snapshot stack).
3. Items 12-15 (supply chain and CI hardening).
4. Items 8-11 (model accuracy and parser hardening).
