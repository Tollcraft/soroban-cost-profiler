import re
with open("ROADMAP.md", "r") as f:
    content = f.read()

resolved = """- [x] **Fallback Resolution Documentation (#163):** Added mermaid diagram to `docs/internals/dwarf_mapping.md` visually defining the DWARF -> name section -> `wasm[pc]` fallback chain.
- [x] **Degenerate Mappings Warning (#162):** Added `check_degenerate_mappings` to `SourceMapper::new` to warn if the ratio of duplicate/None lines is extremely high."""

content = re.sub(r"<<<<<<< HEAD\n- \[x\] \*\*Degenerate Mappings Warning \(#162\):\*\*.*?\n=======\n- \[x\] \*\*Fallback Resolution Documentation \(#163\):\*\*.*?\n>>>>>>> main", resolved, content, flags=re.DOTALL)

with open("ROADMAP.md", "w") as f:
    f.write(content)
