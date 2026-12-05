with open("src/main.rs", "r") as f:
    content = f.read()

import re
content = re.sub(r"<<<<<<< HEAD\n(.*?)\n=======\n>>>>>>> main", r"\1", content, flags=re.DOTALL)
with open("src/main.rs", "w") as f:
    f.write(content)
