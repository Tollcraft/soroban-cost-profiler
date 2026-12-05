# Security Policy

## Reporting a vulnerability

Please report security issues privately via GitHub's "Report a vulnerability" feature
for this repository. Do not open a public issue for undisclosed vulnerabilities.

## Scope

`soroban-cost-profiler` is a local CLI tool. It executes untrusted WASM in a
sandboxed `wasmi` engine with fuel metering, stack limits, and no start function.
It does not provide network services, authentication, payments, or user-data storage.
