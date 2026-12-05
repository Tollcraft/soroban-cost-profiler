with open("src/formatter.rs", "r") as f:
    content = f.read()

import re
content = re.sub(r"<<<<<<< HEAD\n(.*?)=======\n>>>>>>> main\n", r"\1", content, flags=re.DOTALL)
with open("src/formatter.rs", "w") as f:
    f.write(content)
