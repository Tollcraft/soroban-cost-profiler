import re
with open("ROADMAP.md", "r") as f:
    content = f.read()

# We need to find the merge conflict markers and keep both lines.
resolved = """- [x] **Fallback Resolution Documentation (#163):** Added mermaid diagram to `docs/internals/dwarf_mapping.md` visually defining the DWARF -> name section -> `wasm[pc]` fallback chain.
- [x] **Benchmark Address Resolution (#161):** Added `benches/source_map_benchmark.rs` to measure cached vs uncached address-resolution throughput."""

content = re.sub(r"<<<<<<< HEAD\n- \[x\] \*\*Benchmark Address Resolution \(#161\):\*\*.*?\n=======\n- \[x\] \*\*Fallback Resolution Documentation \(#163\):\*\*.*?\n>>>>>>> main", resolved, content, flags=re.DOTALL)

with open("ROADMAP.md", "w") as f:
    f.write(content)
