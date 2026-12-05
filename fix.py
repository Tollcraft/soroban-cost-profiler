with open("ROADMAP.md", "r") as f:
    content = f.read()

import re
resolved = """- [x] **Metrics:** Add `--metric cpu|memory|hostcalls` CLI flag
- [x] **CLI Parsing:** Add `clap` to `src/main.rs` to accept `--wasm`, `--output`, and test arguments."""

content = re.sub(r"<<<<<<< HEAD.*?=======\n(.*?)\n>>>>>>> main", resolved, content, flags=re.DOTALL)
with open("ROADMAP.md", "w") as f:
    f.write(content)
