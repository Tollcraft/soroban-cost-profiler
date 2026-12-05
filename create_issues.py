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
        "title": "[Phase 5] Implement Soroban Host Function Linker Bindings",
        "context": "Currently, `instantiate_module()` in `src/tracer.rs` creates an intentionally empty `wasmi::Linker` because our internal tests rely on \"pure computation\" dummy fixtures. However, real-world Soroban contracts heavily import native host functions (like `vec_new` or `obj_cmp`). Passing a real contract to the profiler right now results in an immediate instantiation failure because these imports cannot be resolved.",
        "task": "Register the real Soroban `Host` functions to the `wasmi::Linker` so that the profiler can successfully instantiate and trace real-world contracts.",
        "independent": "This touches only module instantiation logic in `src/tracer.rs` and the `wasmi` linker setup.",
        "done_criteria": "* The profiler can successfully instantiate and invoke a compiled Soroban contract that uses host functions (e.g., standard SDK data structures).",
        "guidelines": "* You may need to look at how `soroban-env-host` handles `Vm` instantiation and injects host function callbacks into `wasmi`.\n* Avoid heavy restructuring; focus on successfully binding the existing `Host` proxy."
    },
    {
        "title": "[Phase 5] Support CLI flag to pass function arguments (`--args`)",
        "context": "The CLI accepts a target function via `--fn`, but `invoke_function()` in `src/tracer.rs` strictly passes an empty parameter slice `&[]` to the `wasmi` engine. If a contract function requires parameters (like `transfer(to, amount)`), the invocation instantly traps due to a signature mismatch, making the profiler unusable for most state-mutating functions.",
        "task": "Introduce an `--args` CLI flag (or similar mechanism) in `src/main.rs` that accepts arguments (potentially as XDR base64 strings or JSON), decodes them into Soroban `Val`s, and passes them to `invoke_function()`.",
        "independent": "This is a purely CLI-to-Engine bridging feature. It does not affect the tracing, formatting, or aggregation layers.",
        "done_criteria": "* A user can pass arguments to the `--fn` target from the CLI.\n* `invoke_function` successfully executes a function requiring parameters without trapping due to signature mismatches.",
        "guidelines": "* Look at how `stellar contract invoke` passes arguments via the CLI for inspiration.\n* If parsing complex types is out of scope for the MVP, support basic primitives or standard base64-encoded XDR."
    },
    {
        "title": "[Phase 5] Support Ledger State Mocking (`--state`)",
        "context": "The profiler creates a `Host::default()` instance before tracing. This gives the contract a completely blank ledger state. Any contract that attempts to read from storage, verify signatures, or use Soroban auth will trap immediately because the host lacks the necessary environment data.",
        "task": "Provide a mechanism (e.g., a `--state <file.json>` CLI flag) to inject mock ledger data or a pre-configured footprint into the `Host` before tracing begins.",
        "independent": "This adds pre-execution configuration to the `Host` setup in `src/main.rs` and does not interfere with the core tracing loop.",
        "done_criteria": "* A user can supply a ledger snapshot or state file to the profiler.\n* A contract reading from storage retrieves the mocked state instead of trapping.",
        "guidelines": "* Consider integrating with the standard Soroban ledger snapshot format (`soroban-ledger-snapshot` crate) if feasible.\n* Keep the CLI usage as ergonomic as possible."
    },
    {
        "title": "[Phase 5] Add CLI flag to configure the Instruction Ceiling (`--instruction-limit`)",
        "context": "To prevent infinite loops and OOM crashes, the profiler enforces a hardcoded 100,000,000 instruction ceiling in `src/tracer.rs`. While this is a good safety net, users may need to profile exceptionally heavy transactions or intentionally lower the limit to aggressively debug runaway code.",
        "task": "Expose a `--instruction-limit <LIMIT>` flag in `src/main.rs` and wire it up to `ExecutionTracer::with_instruction_ceiling()`.",
        "independent": "This exposes a pre-existing internal API directly to the user via a CLI flag.",
        "done_criteria": "* The `--instruction-limit` flag is available in `clap`.\n* The profiler accurately respects the user-provided limit, trapping cleanly if it is exceeded.",
        "guidelines": "* Set the default value to the existing 100M limit so behavior remains unchanged if the flag is omitted."
    },
    {
        "title": "[Phase 5] Initialize `tracing-subscriber` and support `--verbose` / `--quiet`",
        "context": "The profiler's internals use `tracing::info!`, `warn!`, and `debug!` to log progression and internal state. However, because `src/main.rs` never initializes a `tracing-subscriber`, all these logs are currently invisible to the user. Fatal errors print to stderr, but deep tracing is lost.",
        "task": "Initialize a `tracing-subscriber` in `main.rs` and add standard `--verbose` (or `-v`, `-vv`) and `--quiet` flags to control the log output level.",
        "independent": "This is a strictly CLI/startup-level improvement that enhances observability without altering the profiler's core logic.",
        "done_criteria": "* Logs emit to `stderr` (to avoid polluting `stdout` for piped outputs).\n* The user can adjust verbosity using CLI flags.",
        "guidelines": "* Use `tracing_subscriber::fmt`.\n* Ensure the default log level is appropriately quiet (e.g., `WARN` or `ERROR`) so as not to clutter standard usage."
    },
    {
        "title": "[Phase 5] Support Alternative Output Formats (`--format`)",
        "context": "The profiler is currently hardcoded to write collapsed stack flamegraph files (`.folded`). While this is great for Speedscope, advanced users and CI integrations may want to parse the raw `TraceEvent` stream or a structured JSON tree for custom tooling.",
        "task": "Introduce a `--format <folded|json|raw>` CLI flag that dictates how the final output is serialized.",
        "independent": "This affects only the final output step in the pipeline (`src/main.rs` and `src/formatter.rs`).",
        "done_criteria": "* The user can choose the output serialization format via CLI.\n* Generating `json` outputs valid structured data representing the call tree or event stream.",
        "guidelines": "* Start with basic `serde_json` serialization of the `CallStackNode` tree.\n* Ensure that writing to stdout (`--output -`) respects the chosen format cleanly."
    }
]

for i, issue in enumerate(issues):
    content = template.format(**issue)
    filename = f"issue_{i}.md"
    with open(filename, "w") as f:
        f.write(content)
    
    cmd = ["gh", "issue", "create", "-t", issue["title"], "-F", filename, "-l", "enhancement"]
    subprocess.run(cmd, check=True)
    os.remove(filename)

