import os
import subprocess

template = """> [!IMPORTANT]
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

## Description
**Context:** {context}

**Task:** {task}

**Why it's independent:** {independent}

## What "done" looks like
{done_criteria}

## Implementation guidelines
* Ensure you are strictly following the MVP cuts described in the architecture documents.
* Keep the scope strictly limited to this issue. Do not over-engineer.
{guidelines}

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
"""

issues = [
    {
        "title": "[Phase 6] Refactor source_map: Extract WASM Section Parsing (`WasmSections`)",
        "context": "Phase 6 originally deferred refactoring `src/source_map.rs` (Issue #60) because Phase 3 had not yet started. Now that Phase 3 is complete, the file has ballooned to nearly 2,400 lines of code and tests. The first step to breaking down this monolith is to extract the raw WASM binary parsing logic.",
        "task": "Extract the `WasmSections` struct and all logic related to parsing raw WASM bytes to locate `.debug_*` and `name` sections into a new `src/source_map/wasm.rs` submodule.",
        "independent": "Moving `WasmSections` isolates purely binary traversal logic; it doesn't touch DWARF state or caching semantics, allowing tests to be easily migrated.",
        "done_criteria": "* `WasmSections` and its direct tests are fully moved to `src/source_map/wasm.rs`.\n* `src/source_map.rs` successfully imports and uses the extracted logic without compiling errors.",
        "guidelines": "* Do not alter the actual parsing math or logic, just perform the extraction.\n* Ensure the module is properly declared in a newly scoped `src/source_map/mod.rs` or directly imported."
    },
    {
        "title": "[Phase 6] Refactor source_map: Extract Name Section Fallback (`NameSection`)",
        "context": "The `src/source_map.rs` monolith contains custom logic for reading the WASM custom `name` section and demangling rust symbols as a fallback when DWARF is missing. This logic should not live alongside `gimli` DWARF traversal or caching layers.",
        "task": "Extract the `NameSection` struct, the binary search logic over function names, and the `rustc-demangle` integration into a new `src/source_map/names.rs` submodule.",
        "independent": "The `NameSection` fallback is a standalone execution path invoked only when DWARF resolution fails or is unavailable.",
        "done_criteria": "* `NameSection` and its related tests are extracted into `src/source_map/names.rs`.\n* The monolith successfully imports and uses this new submodule.",
        "guidelines": "* Preserve all `rustc-demangle` configuration precisely as it is."
    },
    {
        "title": "[Phase 6] Refactor source_map: Extract DWARF Traversal (`CodeMap`)",
        "context": "The heaviest component of the 2,400-line `src/source_map.rs` monolith is the `CodeMap` struct, which orchestrates the complex `gimli` operations over DWARF line tables, compilation units, and subprograms.",
        "task": "Extract `CodeMap`, `SourceMapError`, and all `gimli`-related operations into a new `src/source_map/dwarf.rs` submodule.",
        "independent": "`CodeMap` handles purely DWARF extraction and does not depend on the profiler's LRU caching layer or the `name` section fallback layer.",
        "done_criteria": "* `CodeMap` and its extensive tests are moved to `src/source_map/dwarf.rs`.\n* No `gimli` logic remains in the parent orchestrator file.",
        "guidelines": "* Be extremely careful to migrate the correct subset of the 1,100+ line test suite that specifically targets `CodeMap` and DWARF edge cases."
    },
    {
        "title": "[Phase 6] Refactor source_map: Thin out `SourceMapper` Facade and Caching",
        "context": "Once the core WASM parsing, DWARF, and Name Section layers are extracted into submodules, `src/source_map.rs` needs to be transitioned into `src/source_map/mod.rs` to serve purely as the public API facade and internal caching layer.",
        "task": "Convert `src/source_map.rs` to `src/source_map/mod.rs`. Retain the `SourceMapper` struct here to act strictly as an orchestrator that delegates to `dwarf.rs` and `names.rs`, while managing the 4096-entry LRU cache and the new degenerate mapping checks.",
        "independent": "This is the final organizational step that wires the new submodules together and cleans up the public API boundaries.",
        "done_criteria": "* The file is renamed to `src/source_map/mod.rs`.\n* `SourceMapper` retains only the caching, degenerate checking, and orchestration logic.\n* The entire test suite passes without any warnings.",
        "guidelines": "* Review the `RESOLUTION_CACHE_LIMIT` logic to ensure it operates correctly on the responses from the submodules."
    }
]

for i, issue in enumerate(issues):
    content = template.format(**issue)
    filename = f"issue_phase6_{i}.md"
    with open(filename, "w") as f:
        f.write(content)
    
    cmd = ["gh", "issue", "create", "-t", issue["title"], "-F", filename, "-l", "enhancement"]
    subprocess.run(cmd, check=True)
    os.remove(filename)

