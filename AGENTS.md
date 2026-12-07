# fileuploader

Rust (Laravel for Rust) + React SPA. `cargo test --all-targets` is the contract; CI is `.github/workflows/ci.yml`. Design rationale and invariants: `docs/ARCHITECTURE.md`.

- Security boundaries are load-bearing: SSRF/DNS checks, filename and object-key normalization, write-only S3 secrets, no secrets in logs. Never relax one to make a test pass; add a regression test.
- Keep the narrow SQLx store for hot task updates and stream bytes; do not add a second ORM or buffer a whole transfer in memory.
- Change API behavior in code and its contract together: `tests/contract.rs` and `docs/API.md`.
- Do not add prose for rules a test, type, or lint can enforce.
