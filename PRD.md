# Product Requirements Document (PRD): Soroban Cost Profiler

## 1. Product Overview
**Name:** `soroban-cost-profiler`
**Tagline:** Collapsed-stack execution profiles for Soroban smart contracts.

> **It ships as text output.** The shipped tool writes `.folded`, `.json` and `.raw` files and renders no pictures; external viewers draw the flamegraph. See README's Limitations section.
**Role in Tollcraft Suite:** Tier 3 - Diagnostic (The "Why"). It complements Tier 1 (Static Analysis via `soroban-cost-linter`) and Tier 2 (Runtime Measurement via `soroban-budget-assert`).

## 2. Who is this for? (Target Audience)
* **Smart Contract Developers:** Engineers building on Stellar who need to minimize transaction fees and resource consumption.
* **Security Auditors:** Professionals looking for DoS attack vectors where specific inputs cause a massive spike in resource usage.
* **Optimization Engineers:** Developers tasked with squeezing maximum performance out of existing protocols to stay under the Soroban network's strict per-transaction budget limits.

## 3. The Problem
Currently, developers can use `soroban-budget-assert` to determine *if* their contract exceeds a budget (e.g., 8,000,000 CPU instructions), but they lack visibility into *why*. When a test fails due to resource exhaustion, the developer is forced to guess which loops, host function calls, or data structures are responsible for the spike. There is no easy way to introspect the internal execution cost of a Soroban WASM binary during testing.

## 4. What the Product Needs to Do (Core Capabilities)

### 4.1. Execution Tracing
* **WASM Instrumentation:** The tool must be able to hook into the Soroban environment's WASM execution engine during local testing to count the exact number of CPU instructions, memory allocations, and host function calls executed per function.
  > *Status:* the current engine (`wasmi` 2.0) has no instruction hook, so counts are call-boundary counts. Exact instruction costing is tracked in [#252](https://github.com/Tollcraft/soroban-cost-profiler/issues/252) and [#253](https://github.com/Tollcraft/soroban-cost-profiler/issues/253).
* **Granularity:** Tracing must be precise enough to distinguish between different contract function calls and internal Rust functions.
  > *Status:* today the call hook reports no program counter, so frames land at `wasm[0]` and only host frames are attributed; see README's Limitations section.

### 4.2. Source Mapping
* **DWARF Debug Info Resolution:** The tool must parse the DWARF debug information embedded in the compiled Soroban WASM binary.
  > *Status:* `SourceMapper` resolves DWARF and the `name` fallback; today's trace does not yet ask it for addresses other than `0`.
* **WASM-to-Rust Translation:** It must accurately map the raw WASM instruction offsets back to the human-readable Rust source code lines and function names.

### 4.3. Visual Output Generation
* **Format Compatibility:** The profiler must generate output in standard profiling formats (e.g., collapsed stack format) that can be immediately consumed by popular visualization tools like `inferno`, `speedscope`, or standard `flamegraph` generators.
* **Cost Dimensions:** It should allow developers to generate flamegraphs based on different dimensions (e.g., CPU instructions, memory allocated, host function calls).
  > *Status:* `--metric` selects `cpu`, `memory` or `hostcalls`; host-frame costs are real deltas, while the synthetic boundary step stands in for wasm instructions.

### 4.4. Developer Experience
* **Standalone Execution:** The tool runs as a standalone CLI against the compiled WASM binary (e.g., `soroban-cost-profiler --wasm target/.../contract.wasm --fn profile_setup`). 
* **Zero Code Modification:** Developers do not have to manually instrument their smart contract code with tracing macros. However, they may need to expose a dedicated wrapper function in their contract to establish the necessary mock state before executing the target logic.

## 5. Non-Goals (Out of Scope for v1)
* **Live Network Profiling:** The tool will trace execution locally in a simulated environment, not by querying mainnet/testnet transactions.
* **Automated Fixing:** The profiler will only diagnose the issue; it will not rewrite the AST to fix it (that is the domain of `cargo-soroban-fix`).
* **Custom Web Dashboard:** We will rely on existing, battle-tested rendering tools (like `speedscope` or SVG flamegraphs) rather than building a custom HTML dashboard from scratch.

## 6. Success Metrics
* **Resolution Time:** Reduces the time a developer spends finding a resource bottleneck from hours (manual binary search via commenting out code) to seconds.
* **Adoption:** Number of projects generating flamegraphs as part of their CI artifacts alongside `budget-assert` reports.

## 7. Hard Questions & Product Risks
* **Developer Trust in Data:** Native Host Functions (crypto, storage) consume most of the budget. If our tool can only provide cumulative totals for these costs rather than per-call-site attribution, developers might find the flamegraphs too coarse. Combined with skewed line mappings from release-mode optimizations, adoption will fail if the output is not actionable.
* **Friction of Integration (Bespoke Harnesses):** Because we cannot inject `wasmi` tracing hooks into a pre-compiled `cargo test` binary, the profiler MUST run as a standalone CLI executing the `.wasm` file directly. This means developers cannot use their existing Rust test setups; they must compile the contract and potentially write a bespoke entry-point function just to set up the mock ledger state for profiling. This high friction may heavily restrict adoption.
* **The Stripped WASM Precondition:** Soroban developers optimize for small WASM sizes, meaning they typically strip debug info from release builds. To get line numbers, they must set `debug = "line-tables-only"` in `Cargo.toml`. If they forget, the tool will gracefully degrade to raw WASM function indices (or the WASM `name` section) rather than failing entirely. Even when configured correctly, this is subject to the LTO/inlining mangling mentioned in Risk #1.

## 8. Edge Cases to Support (Product Scope)
* **Failed/Panicked Transactions:** The profiler must generate a valid flamegraph even if the contract panics or exceeds the budget midway through execution. Developers need to see the cost leading up to the failure.
* **Multi-Contract Integration Tests:** When developers write integration tests that invoke multiple different contracts sequentially or recursively, the profiler must correctly distinguish and map the costs of each contract separately.
* **Infinite Loops:** The tool must gracefully halt and output a partial trace if a contract enters an infinite loop, rather than hanging the developer's machine or crashing due to memory exhaustion.

## 9. What is Overengineered? (Scope Cuts for v1)
* **Native Flamegraph Rendering:** Building SVG generation directly into our CLI is a "nice to have". For the MVP, we will only output standard folded-stack text files and let users view them in free browser tools like `speedscope.app`.
* **Sub-Instruction Memory Profiling:** Tracking exactly *when* inside a function a single byte is allocated might be too noisy. We can simplify v1 by just profiling CPU instructions, and add memory allocations later as a secondary metric.
