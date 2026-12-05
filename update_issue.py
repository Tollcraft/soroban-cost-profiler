import re

with open('issue220.md', 'r') as f:
    content = f.read()

warning_block = """> [!WARNING]
> **Sequential Dependency:** This issue is the final step of the Phase 6 refactoring sweep. It MUST NOT be started or resolved until issues #217, #218, and #219 have been completed and merged.

## Description"""

content = content.replace("## Description", warning_block)

content = content.replace("**Why it's independent:** This is the final organizational step that wires the new submodules together and cleans up the public API boundaries.", "**Dependencies:** This is NOT an independent issue. It is the final organizational step that wires the new submodules together. It depends strictly on the completion of #217, #218, and #219.")

with open('issue220.md', 'w') as f:
    f.write(content)
