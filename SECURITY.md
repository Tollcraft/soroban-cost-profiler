# Security Policy

## Reporting a vulnerability

Please report security issues privately through GitHub's private advisory form:

  https://github.com/Tollcraft/soroban-cost-profiler/security/advisories/new

Do not open a public issue for undisclosed vulnerabilities.

## Disclosure process

The maintainers acknowledge a vulnerability report within 5 business days and
agree a fix and disclosure timeline with the reporter. Our default is coordinated
disclosure 90 days after the report, brought forward once a patched release is
available. Reporters are credited in the advisory unless they ask not to be.

## Dependency auditing

Dependencies are gated in CI by `cargo deny check` against the policy in
`deny.toml` (advisories, bans, licenses, sources), on every pull request,
on pushes to `main`, and weekly so a new advisory against an unchanged
lockfile surfaces on its own. Known advisories that cannot be fixed yet
are ignored in `deny.toml` only with a written reason and a revisit path.
This complements the malware scan, which fails only on known-malicious
packages.

## Scope

`soroban-cost-profiler` is a local CLI tool. It executes untrusted WASM in a
sandboxed `wasmi` engine with fuel metering, stack limits, and no start function.
It does not provide network services, authentication, payments, or user-data storage.
