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
        "title": "[Phase 6] Open Source Compliance: Add Apache 2.0 LICENSE file",
        "context": "The `README.md` claims the project is licensed under Apache 2.0, but the actual `LICENSE` file is missing from the repository root. Without this file, the codebase is legally exclusive and not technically open source, which causes automatic rejection from open-source grant programs.",
        "task": "Create a `LICENSE` file in the root of the repository containing the standard Apache License 2.0 text.",
        "independent": "This is a purely legal/administrative file addition that does not touch any Rust code.",
        "done_criteria": "* A standard `LICENSE` file exists in the repository root.\n* The license correctly grants open-source permissions (Apache 2.0).",
        "guidelines": "* Use the standard Apache 2.0 boilerplate.\n* Ensure the copyright year and Tollcraft entity are correctly populated if applicable."
    },
    {
        "title": "[Phase 6] Open Source Compliance: Add `CODE_OF_CONDUCT.md`",
        "context": "A Code of Conduct is a standard requirement for almost all modern open-source foundations and grant programs to ensure a welcoming environment for external contributors. The repository currently lacks one.",
        "task": "Add a `CODE_OF_CONDUCT.md` file to the root of the repository.",
        "independent": "This is an administrative document addition that does not impact the profiler's technical logic.",
        "done_criteria": "* A `CODE_OF_CONDUCT.md` file exists in the repository root.",
        "guidelines": "* Use the standard Contributor Covenant (version 2.1 or similar) as the baseline template.\n* Update contact emails/links to point to the Tollcraft maintainers."
    },
    {
        "title": "[Phase 6] Open Source Compliance: Add Pull Request Template",
        "context": "`CONTRIBUTING.md` enforces a strict 'Roadmap Rule' where every PR must include an update to `ROADMAP.md`. However, because there is no GitHub Pull Request template, external contributors are not prompted with this requirement during PR creation, leading to broken rules and friction.",
        "task": "Create `.github/pull_request_template.md` containing a checklist for contributors.",
        "independent": "This only affects GitHub's UI during PR creation and does not touch the Rust codebase.",
        "done_criteria": "* A `.github/pull_request_template.md` exists.\n* The template includes a mandatory checkbox for updating `ROADMAP.md`.\n* The template includes a checklist for running local tests and formatters.",
        "guidelines": "* Keep the template concise so developers don't ignore it.\n* Explicitly mention `cargo fmt`, `cargo clippy`, and `cargo test` in the pre-flight checklist."
    }
]

for i, issue in enumerate(issues):
    content = template.format(**issue)
    filename = f"issue_os_{i}.md"
    with open(filename, "w") as f:
        f.write(content)
    
    cmd = ["gh", "issue", "create", "-t", issue["title"], "-F", filename, "-l", "enhancement"]
    subprocess.run(cmd, check=True)
    os.remove(filename)

