# Rewrite Plan and Record

Status: implemented. This document records the analysis that preceded the rewrite and the decisions that shaped it. It is intentionally factual about the old application, because the rewrite had to preserve capabilities that are easy to lose when changing frameworks.

## 1. What the old application did

The old project at `/home/abc/code/fileuploader` was a Rust service (Axum 0.8) with a React SPA. It was not a simple "upload a local file" application. Its unit of work was a **transfer task**:

- Accept an HTTP/HTTPS URL or a MEGA share link.
- Detect the source, validate it, and refuse private/loopback/metadata destinations.
- Download with a streaming client (HTTP) or `mega-get` (MEGA).
- Upload the bytes to an S3-compatible bucket with S3 multipart upload.
- Persist task state, progress, history, and errors in SQLite.
- Show live progress over SSE in a React UI.
- Let a single administrator log in, edit transfer settings, manage S3 configurations, and run diagnostics.

### Old feature inventory

| Area | Capability |
| --- | --- |
| Sources | HTTP/HTTPS, MEGA public file/folder links, MEGA account sessions through MEGAcmd |
| HTTP | Streaming body, redirects with per-hop validation, Range resume, size limits, timeouts, custom headers, Referer, Cookie, Basic auth |
| MEGA | `mega-get`, server auto-start, `mega-whoami`, isolated temp directory, completion marker, process-group cancel, temp quota and cleanup |
| S3 | Custom endpoint, region, bucket, prefix, path style, TLS, metadata, multipart create/upload/complete/abort, part retries, part concurrency, HeadObject size check, overwrite guard |
| Tasks | Create, list, detail, history, cancel, retry, delete, queue limit, global/source concurrency, restart recovery, attempt counter |
| Progress | Download/upload bytes and speed, percentages, ETA, parts, stage, MEGA file progress, SSE events, periodic persistence |
| Auth | First-run admin setup, login, logout, password change, PBKDF2-SHA256 hashes, in-memory session tokens, HttpOnly cookie |
| Settings | Part size, concurrency, buffers, timeouts, file limits, retries, MEGA paths/limits, persisted in SQLite and editable in the UI |
| S3 config UI | CRUD, secret write-only semantics, bucket listing, connection test |
| Diagnostics | System status, task counts, MEGA status/test, health endpoint |
| Security | SSRF/DNS filtering, path traversal defense, filename sanitization, object key normalization, secret redaction, CSP and related headers |
| Frontend | React + TypeScript + Vite + Tailwind, login, setup, home, tasks, detail, settings, responsive |
| Deployment | Dockerfile + Containerfile, Compose, systemd Quadlet, GHCR workflow, non-root, health check |

### Old architecture

```text
Axum Router
  ├─ src/api/*              JSON handlers + SSE
  ├─ src/auth.rs            PBKDF2 + in-memory sessions + middleware
  ├─ src/state.rs           AppState (db, sessions, settings, services)
  ├─ src/services/http.rs   reqwest + SafeDnsResolver + range streaming
  ├─ src/services/s3.rs     aws-sdk-s3 multipart engine
  ├─ src/services/mega.rs   MEGAcmd process management
  ├─ src/services/task_manager.rs
  ├─ src/progress.rs
  ├─ src/db.rs              SQLx SQLite store + CREATE TABLE IF NOT EXISTS
  ├─ src/models.rs          DTOs/enums/settings
  └─ frontend/              React SPA, served from frontend/dist
```

The old database schema had `settings`, `auth_account`, `s3_configs`, `tasks`, and `task_history`. There was no migration framework; `Store::init_schema` created tables idempotently. Sessions were in memory, so a restart logged everyone out.

### Old API surface

- `GET /healthz`
- `GET /api/auth/status`, `POST /api/auth/setup|login|logout|password`
- `GET/POST /api/tasks`, `GET/DELETE /api/tasks/{id}`, `POST /api/tasks/{id}/cancel|retry`
- `GET /api/events` (SSE)
- `GET/PUT /api/settings`
- `GET/POST /api/s3/configs`, `PUT/DELETE /api/s3/configs/{id}`
- `GET /api/s3/buckets`, `POST /api/s3/test`
- `GET /api/system/status`, `GET /api/system/mega/status`, `POST /api/system/mega/test`

Errors were `{ "error": { "code": "...", "message": "..." } }`.

## 2. Laravel for Rust research

The framework source is `laravel/rust`, crate `laravel-rust` 0.1.6 (the version resolved by Cargo). Its bundled Markdown documentation was read from the crate, including routing, handlers, requests, responses, errors, models, migrations, authentication, sessions, validation, container, tasks/ticks, console, filesystem, and testing.

What the framework provides directly and is used by this project:

- `Application::configure()` with routes, middleware, auth guards, migrations, error handling, service container, ticks, and the HTTP server.
- Session authentication with a `User` model (`#[model]`, `#[derive(Authenticatable)]`, `#[auth(username)]`).
- Database sessions, CSRF protection, encrypted cookies, Bcrypt hashing.
- Typed input (`#[laravel::input]`, `Valid<T>`, `ValidRequest<T>`, `Query<T>`).
- SQLite driver, forward-only Rust migrations, `session::table!`.
- Error types with per-variant HTTP status (`Status` derive) and custom error responders.
- Server-sent events (`EventStream`, `Event`).
- Console commands with clap-derived arguments.
- Ticks with `run_on_shutdown` for graceful shutdown.
- Container services (`app.singleton`) and `Inject<T>`.
- Test client with an isolated database per test and assertions.

What the framework does not provide in a form suitable for this workload, and the supplement chosen:

| Need | Supplement | Reason |
| --- | --- | --- |
| True streaming download without buffering | `reqwest` + `tokio-util` + `bytes` | Laravel's HTTP client is for request/response use, not a long-lived byte stream with Range resume |
| S3 multipart with part progress, abort, retries, HeadObject | `aws-sdk-s3` directly | Laravel's filesystem disk API hides parts and progress; the product needs them |
| MEGA | official `mega-get` process | No mature native MEGA client; the old product deliberately used the official tool |
| High-frequency task row updates | narrow SQLx store on Laravel's SQLite pool | avoids ORM overhead and makes progress writes explicit |
| SPA | existing React app built by Vite | already implements the required UX; no benefit in rewriting it |

The app follows Laravel's directory conventions: `src/app.rs`, `src/routes/`, `src/http/handlers/`, `src/http/middleware/`, `src/models/`, `src/services/`, `src/console/`, `database/migrations/`, `tests/`.

## 3. New architecture

```text
src/app.rs                 Laravel configuration + services + errors + ticks
src/routes/                web.rs (session routes), api.rs (stateless), health.rs
src/http/handlers/         auth, tasks, events, settings, s3_configs, system, frontend
src/http/middleware/       security headers
src/models/                Laravel User + domain DTOs/enums
src/services/              http, s3, mega, task_manager, settings, legacy_auth
src/support/config.rs      database URL, seed flag, private directories
src/db.rs                  task/settings/S3 persistence on Laravel's pool
src/security.rs            SSRF, filenames, object keys, MEGA link validation
src/progress.rs            atomic progress + SSE
database/migrations/       users + sessions
frontend/                  unchanged UI source, built into public/
```

Design rules applied:

1. Handlers only validate and delegate.
2. Domain services do not know about HTTP types.
3. The S3 adapter is the only code that knows `aws-sdk-s3`.
4. Settings are validated in one place (`AppSettings::validate`).
5. The store is constructed from the framework pool, not a second database connection.
6. Background work is started only when serving, never during `migrate` or tests.
7. Errors are domain errors with stable codes, rendered once.

## 4. API compatibility

Kept unchanged:

- Paths and methods for every old endpoint.
- Request field names and JSON casing (including `password` and `auth_password`, which remain part of the public contract).
- Task/status/stage names and DTO fields.
- SSE event names `hello`, `task`, `deleted`, `resync`.
- Error envelope and the main error codes.

Changed:

- Authentication is now Laravel sessions instead of in-memory tokens. Sessions survive a restart because they are stored in SQLite.
- CSRF is enforced. The bundled SPA reads `XSRF-TOKEN`, URL-decodes it, and sends `X-XSRF-TOKEN`. Clients must do the same or send `Sec-Fetch-Site: same-origin`.
- Requests to `/api/*` are expected to be JSON with `Accept: application/json`; guests receive `401` JSON rather than an HTML redirect.
- CORS is disabled. The API is same-origin only.
- Validation failures return `422` with the same error envelope (plus field details where available).
- `POST /api/auth/logout` is idempotent and allowed for guests.
- `GET /up` is added; `/healthz` remains.
- The frontend is served from `public/` by Laravel rather than by a static directory setting.

## 5. Data migration

The old schema is imported by `fileuploader:import-legacy`:

- Attach the old SQLite file read-only.
- `INSERT OR IGNORE` settings, S3 configurations, tasks, and history.
- Copy the single `auth_account` row into `users` as `legacy_hash`/`legacy_salt`/`legacy_iterations` when no user exists.
- Never overwrite rows in the destination.
- Refuse to import the active database.

On first login, the handler verifies the PBKDF2 hash, writes a Bcrypt hash, clears the legacy columns, and signs the user in. Existing tasks keep their IDs and timestamps.

## 6. Test plan

Implemented:

- Unit tests for settings defaults, status parsing, path/name sanitization, private-IP blocking, Content-Disposition parsing, MEGA link validation, and legacy PBKDF2.
- HTTP feature tests for health, SPA shell, first-run setup, setup-once, short credentials, wrong password, anonymous rejection, logout, password rotation, task URL validation (including SSRF), S3 configuration validation, secret non-disclosure, settings validation/persistence, 404s, and the error envelope.
- Optional S3 integration test (`tests/s3_integration.rs`) that runs against MinIO/R2/AWS when `TEST_S3_*` is set.
- Manual end-to-end verification during development: 10 MB public HTTP file → 5 MiB parts → S3-compatible endpoint (moto) → 2 parts → `completed`, object size 10,485,760.
- Manual legacy import and legacy login verification.

The suite does not require external services. CI runs formatting, Clippy with `-D warnings`, all tests, the release build, and a container build.

## 7. Deployment migration

- Same container name (`fileuploader`), same port (8080), same volume paths (`/app/data`, `/app/tmp/mega`), same GHCR image name.
- New required variable: `APP_KEY`. Existing deployments must add it before starting the new image.
- `APP_HOST`/`APP_PORT` are replaced by `SERVER_HOST`/`SERVER_PORT`; `STATIC_DIR` is gone.
- The entrypoint runs `migrate --force`, then serves. Migrations are embedded in the binary.
- The image still installs MEGAcmd and runs as UID 10001.
- Compose, Containerfile, Quadlet files, and `.env.example` were updated together.
