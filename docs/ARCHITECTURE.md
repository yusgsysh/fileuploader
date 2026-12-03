# Architecture

## Goals

The rewrite keeps the original product behaviour while moving the HTTP, session, authentication, validation, migration, and console layers onto Laravel for Rust. Transfer correctness is the priority: bounded memory, bounded concurrency, resumable HTTP, multipart retries, and MEGA process isolation.

## Layers

| Layer | Code | Notes |
| --- | --- | --- |
| HTTP / API | `src/routes`, `src/http/handlers`, `src/http/middleware` | Laravel `Router`, typed `Valid<T>`, `Params`, `Query`, `Json`, `NoContent`, SSE |
| Application | `src/services/task_manager.rs`, `src/services/settings.rs` | Task lifecycle, scheduling, gates, cancellation, settings |
| Domain | `src/models/mod.rs`, `src/progress.rs`, `src/security.rs` | DTOs, enums, progress, SSRF and filename policy |
| Infrastructure | `src/services/http.rs`, `src/services/s3.rs`, `src/services/mega.rs`, `src/db.rs` | Network, object storage, process control, persistence |
| Configuration | `src/config/`, `src/support/config.rs`, environment | Laravel config sections plus operational helpers |
| Tests | `tests/`, unit tests in modules | HTTP feature tests and optional S3 integration |

Laravel owns the request lifecycle. Handlers are thin: they validate, delegate to the application service, and return a response. Domain services never depend on handlers or on Laravel request state.

## Why a narrow SQLite layer

The task row is updated dozens of times per second while a transfer is running: stage, counters, upload ID, object key, temporary directory, and part completion. The original `Store` implements exactly those partial updates with SQLx.

The rewrite keeps that store, but it is constructed from **Laravel's own SQLite pool** (`default_connection_for::<Sqlite>().native_pool()`), so the store, Laravel models, and sessions all use the same database, and tests use the same per-test database Laravel prepares. The split is intentional and narrow:

- Laravel models/migrations own `users` and `sessions`.
- `Store` owns `tasks`, `task_history`, `settings`, `s3_configs`, and the legacy `auth_account` import source.

The store is not a second ORM. It has no query builder, no relationships, and no business logic. Using the ORM for high-frequency partial updates would add overhead and hide the exact SQL that keeps progress writes cheap.

## Request flow

```text
Request
  → Laravel middleware (host/proxy/security headers/session/CSRF)
  → route
  → handler
      → Validate / Params / Query / Inject<Service>
      → TaskManager or Store or S3Service
  → JSON / SSE / SPA shell
  → Laravel error renderer
```

Errors from handlers implement `std::error::Error`, so `?` converts them into a Laravel error. `AppError` carries a status and a stable code. The application registers a single Laravel error responder for `/api/*` that renders:

```json
{ "error": { "code": "bad_request", "message": "..." } }
```

Internal error messages are replaced with `Internal server error`; the full cause is logged.

## Authentication and sessions

- One administrator account, created on first run. The frontend calls `/api/auth/status` and shows the setup form when `setup_required` is true.
- Laravel's session guard (`auth.session::<model::Users<User>>()`), database-backed sessions, and Bcrypt hashes.
- `#[auth(username)]` makes the username the login key.
- Legacy PBKDF2 accounts keep working through the optional `legacy_hash`/`legacy_salt`/`legacy_iterations` columns. The login handler verifies the old hash once, writes a Bcrypt hash, and clears the legacy columns.
- Writes use Laravel CSRF protection. The SPA reads `XSRF-TOKEN` (URL-decoded) and sends `X-XSRF-TOKEN`.
- Login attempts are rate limited per username and IP.

## Transfer pipeline

### HTTP source

1. Validate the URL, reject embedded credentials, and resolve DNS with a resolver that filters private, loopback, link-local, and metadata addresses.
2. Follow redirects one hop at a time, re-validating each destination and dropping cookies/auth headers on cross-origin hops.
3. Read the response body as a stream. Fill a fixed part buffer; do not buffer the whole body.
4. Send parts through a bounded `mpsc` channel to N upload workers.
5. On a broken stream, request `Range: bytes=<received>-` and continue. If the server ignores `Range`, fail the task.

### MEGA source

1. Validate the share link shape and never log the decryption key.
2. Ensure `mega-cmd-server` is running and `mega-whoami` works.
3. Run `mega-get --ignore-quota-warn <link> <task-dir>` in its own process group.
4. Scan the isolated directory, enforce the disk limit, and feed the files through the same S3 engine.
5. A completion marker allows a failed upload to retry without downloading again.
6. Cancel sends a signal to the whole process group and waits for reaping.

### S3

- Client per configuration, cached by configuration ID and `updated_at`.
- `CreateMultipartUpload` → bounded `UploadPart` workers → `CompleteMultipartUpload`.
- Part retries are bounded by `MAX_RETRIES`; cancellation aborts the multipart upload.
- A final `HeadObject` verifies the uploaded size.
- `allow_overwrite=false` checks the object first and refuses to replace it.
- Endpoint, region, credentials, path-style, TLS, and metadata come from the per-task configuration.
- Errors are classified before display: DNS, connect, timeout, access key, signature, 403, and missing bucket are different messages. A network failure is never described as a credential failure.

## Concurrency and shutdown

- `DynamicGate` enforces global, HTTP, and MEGA limits and can be changed at runtime.
- Part uploads use one worker set per task, with `upload_concurrency` and `max_pending_parts` bounding memory.
- The queue rejects work above `MAX_QUEUED_TASKS + MAX_HTTP_TASKS + MAX_MEGA_TASKS`.
- On `SIGTERM`, Laravel stops accepting requests, then the `run_on_shutdown` tick cancels transfers and waits for them to exit. Tasks left running by a hard kill are marked interrupted on the next start.

## Frontend

The React SPA is retained: it already provides the responsive task UI, live progress, settings, and diagnostics, and rewriting it would add risk without user value. It is built by Vite into `public/` and served by Laravel. The root fallback returns the SPA shell; `/api/*` unknown routes return JSON 404s. All requests are same-origin and CORS is disabled.

## Security boundaries

- The API accepts JSON bodies only and rejects cross-site state changes through Laravel CSRF.
- Filenames are sanitized; object keys are normalized and cannot escape the configured prefix.
- S3 secrets are write-only through the API: responses expose `secret_set`, never the secret.
- The S3 SDK error is safe to display; it contains no secret key or signed request body.
- MEGA link keys and Basic-auth values are redacted from task errors.
- Temporary directories are per-task, private (`0700`), and cleaned after success.
