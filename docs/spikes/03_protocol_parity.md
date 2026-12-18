# SPIKE 03: Host Protocol Parity — env-host 28.0.2 vs Live Network

## Objective

The profiler prices a run with the `soroban-env-host` linked into its binary.
Issue #262 asks for three things, with evidence:

1. Which protocol the shipped host can faithfully price, and which it cannot.
2. A protocol-29 snapshot refused by the built CLI, with the exact message.
3. What live mainnet and testnet report from `getNetwork`, with dates.

The issue was filed when live mainnet answered `protocolVersion` 29. The
measurement below, taken 2026-12-17, answers 30 on both networks. This spike
records the measured value, not the value in the issue title.

## Method

No manifest, lockfile, fixture or source file was changed. All measurements
were taken against the checked-out tree and a debug build of the CLI:

```sh
cargo build
./target/debug/soroban-cost-profiler --version
# soroban-cost-profiler 0.1.0
```

`docs/spikes/ledger_protocol_29.json` is a throwaway copy of
`fixtures/state/ledger.json` with only `protocol_version` changed from `28` to
`29`. It exists only to show the refusal and is not a fixture.

## Findings

### 1. The shipped host implements protocol 28

`src/state.rs:121-122` reads the protocol from the host instead of writing it
down:

```rust
pub fn supported_protocol_version() -> u32 {
    soroban_env_host::meta::INTERFACE_VERSION.protocol
}
```

`Cargo.toml` pins `soroban-env-host = { version = "28.0.2", features = ["recording_mode"] }`
with `soroban-ledger-snapshot = "28.0.0"` beside it. The committed snapshot
`fixtures/state/ledger.json` is stamped `"protocol_version": 28`. The CLI's own
refusal text below confirms the value the binary reports: `this profiler's host
implements 28`.

### 2. Live mainnet and testnet report protocol 30 (measured 2026-12-17T02:46:04Z)

Commands:

```sh
curl -s -X POST https://mainnet.sorobanrpc.com \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"getNetwork"}'

curl -s -X POST https://soroban-testnet.stellar.org \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"getNetwork"}'
```

Output, measured 2026-12-17T02:46:04Z:

```json
{"jsonrpc":"2.0","id":1,"result":{"passphrase":"Public Global Stellar Network ; September 2015","protocolVersion":30}}
{"jsonrpc":"2.0","id":1,"result":{"friendbotUrl":"https://friendbot.stellar.org/","passphrase":"Test SDF Network ; September 2015","protocolVersion":30}}
```

So the gap is 28 against 30 on both networks as of that date: two protocol
steps, not the one step the issue title assumed when it said 29. A 29 snapshot
is refused just like a 30 snapshot, because both differ from 28.

### 3. A protocol-29 snapshot is refused by the built CLI

The refusal is the typed error at `src/state.rs:159-168`; the user-visible text
is formatted at `src/state.rs:100-107`. Measured run, with the no-debug
warning elided and only the error line shown:

```console
$ soroban-cost-profiler --wasm reads_ledger.wasm --fn read_sequence --state ledger29.json --output out.folded
error: ledger29.json declares protocol 29 and this profiler's host implements 28. Cost tables differ between protocols, so a snapshot from another protocol is refused rather than silently re-stamped; set `protocol_version` to 28 only when the ledger really is that protocol.
$ echo $?
1
$ ls out.folded
ls: out.folded: No such file or directory
```

The file is refused before the contract runs, so no profile is written.
`reads_ledger.wasm` is the 55-byte `READS_LEDGER` test module in `src/main.rs`
(`(module (import "x" "3" (func (result i64))) (func (export "read_sequence")
(result i64) call 0))`). Re-stamping protocol 29 to 28 would price the contract
with protocol-28 cost tables and report them as protocol 29, which is the one
thing a profile cannot survive.

### 4. Claims this profiler can and cannot make about mainnet

| Claim | Can it be made today? | Evidence |
|---|---|---|
| Relative shape: which function or stack path carries more cost inside one run | Yes | Host-frame costs are budget deltas around host boundaries (`src/tracer.rs`); same binary, same metric on both sides of `compare` |
| Call-boundary counts | Yes | One synthetic step per call boundary (`src/tracer.rs:372`, `record_step(0, 1, 0)`), plus host-call count with `--metric hostcalls` |
| Host-frame attribution (`host[0]`) | Yes | Host calls are linked and costed from the real `Host` budget; `fixtures/build.sh`'s `memory_heavy_loop` measures 102 host calls at 100 iterations |
| Protocol-29 or protocol-30 cost-table pricing | No | Host pins `soroban-env-host` 28.0.2 and `INTERFACE_VERSION.protocol == 28` (`src/state.rs:121-122`); refusal above |
| Anything read off a protocol-29 or protocol-30 snapshot | No | A snapshot whose `protocol_version` is not 28 is refused (`src/state.rs:159-168`) |
| A figure presented as what mainnet will charge | No | Network is protocol 30 (measured 2026-12-17); host prices protocol 28. Treat numbers as a shape, not a forecast |
| Per-instruction wasm cost | No | `wasmi` 2.0 exposes no instruction hook or program counter; frames land at `wasm[0]` (README Limitations) |

### 5. Tier-drift wording agrees with the published risks page

Section 5 of `Tollcraft/docs`'s cost-profiler risks page
(`src/cost-profiler/reference/risks.md`) says:

> Tier 3's profiler builds against `soroban-env-host` 28.0.2. Tier 2
> (budget-assert) targets `soroban-sdk` 27.0.3 / `stellar-xdr` 27.0.0, i.e.
> Protocol 27. A profile and a budget assertion on one contract are therefore
> priced against different tables, which is a reason to treat profile numbers as
> a *shape* rather than a forecast of what the network will charge.

This spike does not contradict that wording. Tier 3's host is still 28.0.2
(protocol 28), Tier 2 is still protocol 27, and live is now protocol 30
instead of 29, so the warning is stronger, not different: profile numbers are
a shape, not a forecast.

### 6. Upgrade blockers, and the evidence each needs

1. **`[patch.crates-io]` ed25519-dalek pin.** `Cargo.toml` forces
   `ed25519-dalek = { path = "vendor/ed25519-dalek-2.1.1" }` because crates.io
   otherwise resolves 3.0.x, whose `rand_core` traits do not match
   `soroban-env-host`'s `testutils` code. A host bump needs evidence that the
   new `soroban-env-host` builds with, or without, that patch.
2. **Two host lineages in one lockfile.** The root pins `soroban-env-host`
   28.0.2, while `fixtures/dummy-contract/Cargo.toml` uses `soroban-sdk =
   "21.7"`, which pulls `soroban-env-host` 21.2.1; `Cargo.lock` resolves both
   28.0.2 and 21.2.1. A bump needs evidence about which lineage the fixture
   build and tests then use, and whether both can coexist in the lockfile.
3. **Dependency rules.** `AGENTS.md` rule 3 forbids `inferno` and SVG rendering
   libraries to keep the dependency tree small. A host bump needs evidence that
   the new tree stays within the project's dependency limits and does not
   enable `testutils` (which pulls `arbitrary` and is rejected by the same
   rule).
4. **Reproof of the protocol gate.** After any bump, the new
   `INTERFACE_VERSION.protocol` must be measured, `fixtures/state/ledger.json`
   must match it or be regenerated in the same change, and the refusal message
   must be re-measured with a snapshot of the next protocol.

Bumping `soroban-env-host` or `soroban-ledger-snapshot`, changing host
bindings, or changing Tier A/B limits in `budget-assert` is out of scope for
issue #262 and was not done here.

## Measurement log

- 2026-12-17T02:46:04Z — `getNetwork` on `https://mainnet.sorobanrpc.com` and
  `https://soroban-testnet.stellar.org`: both `protocolVersion: 30`.
- 2026-12-17 — built CLI from this tree; protocol-29 snapshot refused with exit
  `1` and the verbatim message above; no output file created.
- 2026-12-17 — host protocol read from `src/state.rs:121-122` and confirmed by
  the refusal text (`host implements 28`).
