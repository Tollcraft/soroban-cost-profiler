# Fuzzing

Two parsers read data this tool did not create:

- `SourceMapper::new` reads a WASM binary and its DWARF sections.
- `OutputFormatter::parse_folded` reads a `.folded` file.

Each has a cargo-fuzz target in `fuzz/`. A panic in either parser is a bug,
because both are supposed to return `Ok` or an error value.

The fuzz crate is its own workspace. It is not a member of the root workspace,
so `cargo test --workspace`, `cargo clippy --workspace` and `cargo build` do
not build it.

## Prerequisites

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
```

## Targets

| Command | Input | Entry point |
|---|---|---|
| `cargo fuzz run source_map` | arbitrary bytes | `SourceMapper::new` |
| `cargo fuzz run folded` | arbitrary UTF-8 | `OutputFormatter::parse_folded` |

## Seed the corpus

The corpus starts from the committed fixtures:

```sh
mkdir -p fuzz/corpus/source_map fuzz/corpus/folded
cp fixtures/dwarf_probe/dwarf_probe.wasm fuzz/corpus/source_map/
cp tests/traces/*.folded fuzz/corpus/folded/
```

The two `.folded` traces are also committed under `fuzz/corpus/folded/`.

## Run a bounded fuzz

Give every run a wall-clock budget:

```sh
cargo fuzz run --target x86_64-unknown-linux-gnu source_map -- -max_total_time=60
cargo fuzz run --target x86_64-unknown-linux-gnu folded -- -max_total_time=60
```

Use your host target (for example `aarch64-apple-darwin` on Apple Silicon) instead of
`x86_64-unknown-linux-gnu` on another platform. On Linux, pass the GNU target explicitly:
cargo-fuzz may otherwise pick the musl target, where the address sanitizer and static libc
do not work together.

The CI workflow `.github/workflows/fuzz-smoke.yml` runs both targets for 30
seconds each on pull requests that touch the parsers, the fuzz crate or the
seeds. The job has a 15-minute timeout.

## When a crash is found

The failing input is written under `fuzz/artifacts/<target>/`. Reproduce it:

```sh
cargo fuzz run source_map fuzz/artifacts/source_map/<crash-file>
cargo fuzz run folded fuzz/artifacts/folded/<crash-file>
```

Fix the panic, then add the input as a regression test in the relevant module
(`src/source_map/mod.rs` or `src/formatter.rs`) so `cargo test --workspace`
keeps it fixed. In CI, the job fails on the crash and uploads the `fuzz/artifacts`
folder as the `fuzz-artifacts` workflow artifact.
