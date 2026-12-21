# Architecture Essentials

**Goal:** A quick-reference outline of critical architectural decisions for the `soroban-cost-profiler`.

## 1. Core Tech Stack
* **Language:** Rust
* **Execution & Tracing:** `wasmi` (engine) + `soroban-env-host` (the host functions a contract imports; `soroban-ledger-snapshot` reads a `--state` file into it)
* **Source Mapping:** `gimli` / `addr2line` (parsing DWARF `.debug_info` & `.debug_line`)
* **Visualization:** text output only (`.folded`, `.json`, `.raw`); external tools such as `speedscope.app`, `flamegraph.pl` or `inferno` render it

## 2. The Profiling Pipeline
1. **Tracer:** Intercepts `wasmi` call boundaries (and host calls) to emit `TraceEvent`s; one synthetic step per boundary, since `wasmi` 2.0 has no instruction hook.
2. **Aggregator:** Accumulates events into a logical call stack tree, computing inclusive/exclusive costs.
3. **Source Mapper:** Translates raw WASM program counters (PCs) in the tree to human-readable Rust source lines using DWARF.
4. **Formatter:** Serializes the resolved tree into `.folded`, `.json` or `.raw` text. It does not render a picture; external tools read the folded file.

## 3. Key Data Models
* **`TraceEvent`**: Raw data from the engine. `(pc, cost_delta, event_type)`
* **`CallStackNode`**: Aggregated tree node. `(inclusive_cost, exclusive_cost, children_nodes)`
* **`SourceFrame`**: Resolved code location. `(function_name, Option<file_path>, Option<line_number>)`

## 4. Critical Constraints & Decisions
* **Zero-Code-Instrumentation:** The profiler must work on compiled WASM without developers adding tracing macros. However, they *must* configure `[profile.profiling] inherits = "release", debug = "line-tables-only"` in their `Cargo.toml` to preserve DWARF data safely.
* Cost Metric:** Primary metric is Soroban CPU instructions, but the architecture must support memory allocations as a secondary dimension.
* **Deterministic Output:** Tracing must be fully deterministic based on the WASM execution rules of the Soroban environment.
* **Standard Formats:** Output must be compatible with standard folded-stack formats so users can view it in their own renderer (e.g., speedscope or `flamegraph.pl`); there is no built-in SVG generator.

## 5. Hard Questions (What Could Break?)
* **DWARF vs. Optimizations:** Soroban contracts must be profiled in `--release` to get accurate costs, but release optimizations (inlining/LTO) destroy source mapping. The flamegraph might point to inaccurate or "unknown" lines.
* **Host Function Attribution Limits:** Most costs occur inside native Host Functions (like crypto). The public `Budget` API only yields cumulative totals per `CostType`, so a host call is costed as the budget delta read around it — one opaque `host[…]` block per call site, not a breakdown inside it — unless we tap into unstable internal hooks (`invocation_metering`). The wasm between host calls is costed separately, from `wasmi` fuel deltas read at the host bindings (#253): a different meter (fuel, which Soroban prices at 4 CPU instructions a unit), never added into the host delta, and still not splittable across wasm frames without a program counter.
* **Tracing Overhead (OOM):** Buffering 100M 32-byte events consumes ~3.2GB of RAM (up to 6.4GB during reallocation) causing CI crashes. We strictly use sampled/boundary tracing instead of 1:1 instruction buffering.
* **Upstream Breakage:** Hooking into `wasmi` or `soroban-env-host` internals (like `invocation_metering`) means any major upstream update by Stellar will break the profiler.
* **Stripped WASM Binaries:** Soroban developers naturally strip debug info. If they forget to enable `debug = "line-tables-only"`, the tool falls back to raw WASM function indices. NOTE: Enabling debug info does *not* fix the LTO/mangling risk above—both are additive. Downstream tools (`wasm-opt`) may also strip this regardless of Cargo config.

## 6. Edge Cases & Blind Spots
* **Cross-Contract Calls:** If Contract A calls Contract B, the execution context switches to a new WASM binary. The source mapper must dynamically switch DWARF tables, or else it will map Contract B's instructions to random lines in Contract A.
* **Panics & Abrupt Halts:** If the contract panics mid-execution, the profiler must gracefully flush and render the incomplete tree rather than losing the entire trace.
* **Infinite Loops:** Unbounded loops will generate infinite trace events and OOM the profiler. We must enforce a hard instruction ceiling (e.g., network max) to halt and flush.

## 7. What is Overengineered? (MVP Cuts)
* **Embedded SVG Rendering:** Compiling `inferno` into our CLI is unnecessary bloat. v1 should just output a `.folded` text file for users to drop into `speedscope.app`.
* **Streaming Aggregation vs Sampled Emission:** Streaming every event into the aggregator on-the-fly would destroy performance via 100M hash-map lookups. Conversely, buffering 100M 32-byte events would consume ~3.2GB of RAM and OOM CI runners. **The V1 Cut:** We use Boundary/Sampled tracing. We only emit events on `Call`/`Return`, and accumulate instruction costs locally, flushing a `Step` event only at a configurable sampling interval (e.g., every 1,000 instructions). The hard 100M instruction ceiling is retained to halt infinite loops.
* **Custom DWARF Parsing:** Manually parsing DWARF sections is prone to edge cases. We should lean on the high-level `addr2line` crate instead of writing custom `gimli` logic.
