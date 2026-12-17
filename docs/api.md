# API

## Raw event format

`--format raw` writes the stage 1 trace before symbolization and before the call tree is folded. Each
line is one event:

```text
kind pc=<n> cpu=<n> mem=<n>
```

`kind` is `call`, `return` or `step`. Raw output carries `cpu` and `mem` deltas on every event, so
`--metric` is ignored and no function ranking is printed. The writer is `src/formatter.rs:293`; its
shape is tested at `src/formatter.rs:1159`.

Run it against the repository fixture:

```console
$ soroban-cost-profiler --wasm fixtures/dwarf_probe/dwarf_probe.wasm --fn caller_of_heavy --format raw
2 trace events written to profile.raw
$ cat profile.raw
call pc=0 cpu=0 mem=0
return pc=0 cpu=0 mem=0
```

`--output -` sends the same event lines to stdout instead of a file.
