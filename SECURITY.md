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

## Scope

`soroban-cost-profiler` is a local CLI tool. It executes untrusted WASM in a
sandboxed `wasmi` engine with fuel metering, stack limits, and no start function.
It does not provide network services, authentication, payments, or user-data storage.
