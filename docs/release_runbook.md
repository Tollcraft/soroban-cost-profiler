# Release runbook

Two workflows exist. `release.yml` is the manual, draft-only, four-platform
pipeline described below: it has no `v*` tag trigger and never publishes on its
own. `publish.yml` (#292) is the tag-triggered crates.io publish, described in
the last section.

## Who owns the ref

A repository maintainer (the Tollcraft core team listed in `README.md`) owns
the release decision: the tag name, the commit it points to, and the moment a
draft release becomes public. Contributors do not create tags or releases.

## Version rule

The release tag is `v<version>` where `<version>` is the `version` field in
`Cargo.toml` at the selected ref. All four binaries get that version in their
file name. If `Cargo.toml` says `0.1.0`, the tag is `v0.1.0` and the draft is
titled `soroban-cost-profiler v0.1.0`. Do not reuse a version that already has
a public release.

## What the workflow does

`.github/workflows/release.yml` runs only on `workflow_dispatch`. It takes two
inputs:

- `ref`: the commit SHA, branch or tag to build.
- `dry_run`: boolean. `true` is the default.

Steps:

1. Four build jobs run `cargo build --release --locked` for
   `x86_64-unknown-linux-gnu`, `x86_64-apple-darwin`, `aarch64-apple-darwin`
   and `x86_64-pc-windows-msvc`.
2. Each build job uploads one binary artifact named
   `soroban-cost-profiler-<version>-<target>`.
3. The release job downloads all four binaries, writes `SHA256SUMS` over
   exactly those four files, and verifies it with `sha256sum -c`.
4. On a dry run it uploads the binaries and `SHA256SUMS` as the workflow
   artifact `release-dry-run-bundle` and stops. No release is opened.
5. On a real run (`dry_run: false`) it calls `gh release create` with
   `--draft`, the `--target` of the chosen ref, and the four binaries plus
   `SHA256SUMS` as assets.

The build jobs hold `contents: read`. Only the release job holds
`contents: write`. Every `uses:` line is pinned to a full commit SHA.

## What the workflow refuses to do

- It does not publish to crates.io or any other registry.
- It does not reserve a crate name.
- It does not run `git tag` or `git push`.
- It does not create a public release. Publishing the draft is a maintainer
  action in the GitHub UI or with `gh release edit <tag> --draft=false`.
- It does not build from a floating ref chosen by the workflow; the maintainer
  supplies `ref` each time.

## Commands

Dispatch a dry run from the command line:

```sh
gh workflow run release.yml -f ref=<commit-sha> -f dry_run=true
gh run list --workflow release.yml
gh run watch <run-id>
```

Download and check the dry-run bundle:

```sh
gh run download <run-id> -n release-dry-run-bundle -D release-dry-run
cd release-dry-run
sha256sum -c SHA256SUMS
```

Open a draft after a clean dry run:

```sh
gh workflow run release.yml -f ref=<commit-sha> -f dry_run=false
```

Then review the draft release, check the assets and `SHA256SUMS`, and publish
it yourself only when the commit and version are right.

## Rollback of a discarded draft

If the draft is wrong, delete it before publishing:

```sh
gh release delete v<version> --yes
```

A draft that was never published has no public release. If a tag was created
by mistake, a maintainer removes it separately with `git push origin
:refs/tags/v<version>`; the workflow never creates or deletes a ref. Delete the
`release-dry-run-bundle` and `binary-*` workflow artifacts when they are no
longer needed; they expire after seven days.

## Publishing to crates.io (`publish.yml`)

`.github/workflows/publish.yml` runs when a `v*` tag is pushed. A maintainer
creates the tag; contributors do not. The workflow refuses unless the tag is
`v<version>` for the `version` in `Cargo.toml` and the tagged commit is on
`main`. It then:

1. runs `cargo test --workspace --locked` and builds the release binary;
2. attests the binary with `actions/attest-build-provenance`;
3. runs `cargo publish --locked` using the `CARGO_REGISTRY_TOKEN` repository
   secret (the job stops with a clear message if the secret is unset);
4. creates a public GitHub release with the Linux binary, `version.txt` (its
   `--version` output) and `SHA256SUMS`.

Publishing comes before the release because a crates.io version can be yanked
but never deleted. If step 3 succeeds and step 4 fails, create the release by
hand; do not re-run step 3, because that version exists.

Before the first tag, a maintainer adds the `CARGO_REGISTRY_TOKEN` secret
(a crates.io token scoped to publishing this crate). Check a binary with:

```sh
gh attestation verify soroban-cost-profiler-<version>-x86_64-unknown-linux-gnu --repo Tollcraft/soroban-cost-profiler
```
