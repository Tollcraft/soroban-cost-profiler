#![no_main]

use libfuzzer_sys::fuzz_target;

// Feed arbitrary bytes to the WASM / DWARF parser. Any input must return
// Ok or Err; a panic is a bug.
fuzz_target!(|data: &[u8]| {
    let _ = soroban_cost_profiler::source_map::SourceMapper::new(data);
});
