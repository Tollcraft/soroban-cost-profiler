with open("src/main.rs", "r") as f:
    content = f.read()

import re
resolved = """    OutputFormatter::print_top_functions(&call_tree, &cli.metric, 10);

    std::fs::write(&cli.output, output).map_err(|error| {
        format!(
            "failed to write folded stack to {}: {error}",
            cli.output.display()
        )
    })"""

content = re.sub(r"    std::fs::write\(&cli\.output, output\)\.map_err\(\|error\| \{\n        format!\(\n            \"failed to write folded stack to \{\}: \{error\}\",\n            cli\.output\.display\(\)\n<<<<<<< HEAD\n        \);\n    \}\n\n    OutputFormatter::print_top_functions\(&call_tree, &cli\.metric, 10\);\n=======\n        \)\n    \}\)\n>>>>>>> main", resolved, content, flags=re.DOTALL)

with open("src/main.rs", "w") as f:
    f.write(content)
