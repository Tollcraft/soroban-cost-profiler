> [!IMPORTANT]
> **System Directive: Mandatory Context Review**
> Before proposing a solution or writing code, you MUST parse and strictly adhere to the constraints defined in the following state documents:
> - [PRD.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/PRD.md)
> - [ARCHITECTURE.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/ARCHITECTURE.md)
> - [ARCHITECTURE_ESSENTIALS.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/ARCHITECTURE_ESSENTIALS.md)
> - [ROADMAP.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/ROADMAP.md)
> - [CONTRIBUTING.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/CONTRIBUTING.md)
> - [AGENTS.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/AGENTS.md) / [CLAUDE.md](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/CLAUDE.md)
> 
> **Operating Constraints:** Do not extrapolate beyond the specified scope or rely on baseline assumptions. You must autonomously verify that the code passes all CI gates (`cargo check`, `cargo clippy`, `cargo test`) before marking this task as complete.

> [!WARNING]
> **Sequential Dependency:** This issue is the final step of the Phase 6 refactoring sweep. It MUST NOT be started or resolved until issues #217, #218, and #219 have been completed and merged.

## Description
**Context:** Once the core WASM parsing, DWARF, and Name Section layers are extracted into submodules, `src/source_map.rs` needs to be transitioned into `src/source_map/mod.rs` to serve purely as the public API facade and internal caching layer.

**Task:** Convert `src/source_map.rs` to `src/source_map/mod.rs`. Retain the `SourceMapper` struct here to act strictly as an orchestrator that delegates to `dwarf.rs` and `names.rs`, while managing the 4096-entry LRU cache and the new degenerate mapping checks.

**Dependencies:** This is NOT an independent issue. It is the final organizational step that wires the new submodules together. It depends strictly on the completion of #217, #218, and #219.

## What "done" looks like
* The file is renamed to `src/source_map/mod.rs`.
* `SourceMapper` retains only the caching, degenerate checking, and orchestration logic.
* The entire test suite passes without any warnings.

## Implementation guidelines
* Ensure you are strictly following the MVP cuts described in the architecture documents.
* Keep the scope strictly limited to this issue. Do not over-engineer.
* Review the `RESOLUTION_CACHE_LIMIT` logic to ensure it operates correctly on the responses from the submodules.

## PR guidelines
* Get assigned before starting.
* PR description must include: `Closes #[this issue]`.
* Check off the corresponding box in `ROADMAP.md` upon completion!

---

### **Contact & Support**
- [Telegram](https://t.me/+Gflo5jZStw1jMjE0)
- [Discord](https://discord.gg/5aprtMSyR)

---
### 📋 Before you start
Please read our [Code Quality Standards](https://github.com/Tollcraft/soroban-cost-profiler/blob/main/CONTRIBUTING.md). Before submitting a PR, ensure you run:
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`

