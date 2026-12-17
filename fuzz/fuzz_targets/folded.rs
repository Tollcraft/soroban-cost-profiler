#![no_main]

use libfuzzer_sys::fuzz_target;

// Feed arbitrary UTF-8 text to the .folded parser. Any input must return
// Ok or a parse error string; a panic is a bug.
fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = soroban_cost_profiler::formatter::OutputFormatter::parse_folded(text);
});
