# Architecture

## Shape

```text
Browser (React SPA)
   │ JSON + session cookie + SSE
   ▼
Laravel for Rust
   ├─ routes / handlers / validation / auth / sessions / errors
   ├─ TaskManager ──► HTTP downloader ──► bounded part channel ──► S3 multipart
   ├─ MEGA service ──► mega-get ──► isolated temp dir ──► same S3 engine
   ├─ TorrentService ──► long-lived librqbit Session ──► per-task temp dir ──► same S3 engine
   └─ SQLite store (tasks, settings, S3 configurations, history, torrent files/selection) + progress/SSE
```

Laravel owns the request lifecycle. Handlers validate, delegate, and return a response; domain
services do not depend on handlers or on Laravel request state. `src/services/s3.rs` is the only
file that imports `aws-sdk-s3`, and `tests/contract.rs` enforces that boundary.

## Why this stack

Laravel for Rust owns routing, sessions, authentication, validation, migrations, console, and SSE.
Four pieces stay custom because the framework abstractions hide what the product needs: `reqwest`
byte streams with `Range` resume (the framework HTTP client is request/response), `aws-sdk-s3`
multipart with per-part progress and abort (the filesystem disk API hides parts), the official
`mega-get` process (there is no mature native client), and the narrow SQLx store for high-frequency
task rows.

## Why the narrow SQLite layer

A running task rewrites its row several times per second: stage, counters, upload ID, object key,
temp directory, part completion. `src/db.rs` updates exactly those columns with SQLx on Laravel's
own SQLite pool, so tasks, settings, sessions, and tests share one database. Laravel models and
migrations own `users` and `sessions`; the store owns the high-frequency transfer rows.

The store is not a second ORM: no query builder, no relationships, no business logic. Using the
ORM for these partial updates would add overhead and hide the SQL that keeps progress writes cheap.

## Invariants worth knowing

- HTTP transfers stream: a fixed part buffer feeds a bounded channel; the body is never fully
  buffered or written to disk. A broken stream resumes with `Range`; a server that ignores the
  range fails the task instead of faking progress.
- Every redirect hop is re-validated, and DNS is filtered for private, loopback, link-local,
  metadata, 6to4, and Teredo destinations (`src/security.rs`).
- MEGA runs only through the official `mega-get` in a per-task directory and process group; a
  completion marker lets a failed upload retry without downloading again.
- BitTorrent uses one long-lived `librqbit` session owned by `src/services/torrent.rs` (no
  per-task session and no separate service process). Handlers only call TaskManager; downloads
  land in a per-task directory and are uploaded through the same S3 multipart engine. Torrent
  tasks and file selections live in SQLite; complete downloads are marked so retries upload the
  local files without re-downloading, and active torrent tasks are requeued on startup.
- API errors render once through `AppError`; internal text never reaches a client.
- S3 secrets are write-only and never logged. Temporary directories are per-task and private.

## Known limitations

- SQLite stores S3 secrets, task credentials, and cookies in plaintext at rest. `APP_KEY` already
  exists; encrypting them needs a key-versioned migration.
- `CREATE TABLE IF NOT EXISTS` does not evolve the store-owned tables when a column is added.
- The queue is `pending` rows plus in-memory gates, not a durable lease; a hard crash requires a
  manual retry. A `jobs(task_id, state, lease_until)` dispatcher would make recovery automatic.
- The MEGA download ticker still walks the task directory on the async runtime
  (sampled every other tick); the status endpoint and the startup scans were
  moved off that path.
