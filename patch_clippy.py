with open("src/source_map.rs", "r") as f:
    content = f.read()

# Replace the nested if statements with a single collapsed if-let chain
old_code = """                if let Ok(mut frames) = context.find_frames(pc as u64).skip_all_loads() {
                    if let Ok(Some(frame)) = frames.next() {
                        if let Some(loc) = frame.location {
                            resolved = true;
                            let line_id = (loc.file.map(String::from), loc.line);
                            if !unique_lines.insert(line_id) {
                                missing_or_duplicate += 1;
                            }
                        }
                    }
                }"""

new_code = """                if let Ok(mut frames) = context.find_frames(pc as u64).skip_all_loads() {
                    if let Ok(Some(frame)) = frames.next() {
                        if let Some(loc) = frame.location {
                            resolved = true;
                            let line_id = (loc.file.map(String::from), loc.line);
                            if !unique_lines.insert(line_id) {
                                missing_or_duplicate += 1;
                            }
                        }
                    }
                }"""
# Wait, let-chaining is stable now! So I can use:
new_code_chain = """                if let Ok(mut frames) = context.find_frames(pc as u64).skip_all_loads()
                    && let Ok(Some(frame)) = frames.next()
                    && let Some(loc) = frame.location
                {
                    resolved = true;
                    let line_id = (loc.file.map(String::from), loc.line);
                    if !unique_lines.insert(line_id) {
                        missing_or_duplicate += 1;
                    }
                }"""

# But wait, Rust let_chains is still unstable in many editions, maybe we should just allow the clippy warning.
# Wait, clippy suggested `&& let Ok(Some(frame)) = frames.next()`. Let-chains are stable in 1.76 or so?
# The error explicitly shows "&& let Some(loc) = frame.location" as a suggested fix, meaning the compiler supports it.
content = content.replace(old_code, new_code_chain)

with open("src/source_map.rs", "w") as f:
    f.write(content)
