# API

All routes are same-origin. Authentication uses Laravel's session cookie. Mutating browser requests must also send the CSRF token from the `XSRF-TOKEN` cookie in the `X-XSRF-TOKEN` header (URL-decode the cookie value first). The bundled SPA does this automatically. Login failures are rate limited.

Responses are JSON. Errors use a stable envelope:

```json
{ "error": { "code": "not_found", "message": "Task not found" } }
```

| Status | Typical code |
| --- | --- |
| 400 | `bad_request` |
| 401 | `unauthorized` |
| 404 | `not_found` |
| 409 | `conflict` |
| 422 | `validation_error` |
| 429 | `too_many_tasks` / `too_many_requests` |
| 502 | `upstream_error` |
| 503 | `service_unavailable` |
| 500 | `internal_error` |

Internal messages never reach clients; only `abort_with`-style domain messages do.

## Health

### `GET /healthz`

No session. Returns `200 {"status":"ok"}` when SQLite answers `SELECT 1`; otherwise `503`.

### `GET /up`

Laravel's built-in liveness page. No database check.

### `GET /api/version`

Stateless. Reports the application, Laravel Rust, and build versions.

## Authentication

### `GET /api/auth/status`

```json
{ "setup_required": true, "authenticated": false, "username": null }
```

### `POST /api/auth/setup`

Creates the sole account. Rejected with `409` after the first account exists.

```json
{ "username": "admin", "password": "at-least-8-characters" }
```

Returns the `AuthStatus` and sets the session cookie.

### `POST /api/auth/login`

```json
{ "username": "admin", "password": "..." }
```

`401` on a bad username or password. `429` after too many failures.

### `POST /api/auth/logout`

Invalidates the session. Safe to call when already signed out.

### `POST /api/auth/password`

Authenticated.

```json
{ "current_password": "...", "new_password": "..." }
```

Verifies the current credential, hashes the new one with Bcrypt, and invalidates the other sessions.

## Tasks

### `GET /api/tasks?limit=200`

Returns tasks newest first. `limit` is clamped to `1..=1000`.

### `POST /api/tasks`

```json
{
  "url": "https://example.com/file.bin",
  "source_type": "auto",
  "s3_config_id": "default",
  "bucket": "downloads",
  "object_key": "incoming/file.bin",
  "filename": "file.bin",
  "user_agent": "optional",
  "referer": "optional",
  "cookie": "optional",
  "headers": { "x-custom": "value" },
  "auth_username": "optional",
  "auth_password": "optional",
  "allow_overwrite": false
}
```

`source_type` is `auto`, `http`, or `mega`. `auto` detects MEGA links. `s3_config_id`, `bucket`, `object_key`, and `filename` fall back to the selected configuration and the response headers. Returns `201` with the task DTO. Validation includes URL safety, MEGA link shape, filename sanitization, object-key normalization, header limits, and the queue limit.

### `GET /api/tasks/{id}`

Returns the task DTO plus `history[]` (one row per attempt).

### `POST /api/tasks/{id}/cancel`

Requests cancellation. Returns the updated task.

### `POST /api/tasks/{id}/retry`

Requeues a failed or cancelled task, keeping its configuration and temporary MEGA download when possible.

### `DELETE /api/tasks/{id}`

Deletes a task. If a multipart upload is in flight, it aborts; temporary MEGA directories are removed. Returns `204`.

## Live events

### `GET /api/events`

Authenticated server-sent events. Event names:

- `hello` — `{ "time": "...", "version": "..." }`
- `task` — a full task DTO
- `deleted` — a task ID
- `resync` — sent after a slow client falls behind; refresh the task list

SSE connections close on shutdown so browsers reconnect to the new instance.

## Settings

### `GET /api/settings`

Returns the full transfer settings object.

### `PUT /api/settings`

Accepts the same object and validates every limit. Examples: part size 5 MiB–5 GiB, upload concurrency 1–16, HTTP concurrency 1–32, queue limit 1–1000. Changes apply to new tasks immediately.

## S3 configurations

### `GET /api/s3/configs`

Returns saved configurations. Secrets are represented only by `secret_set: true`.

### `POST /api/s3/configs`

```json
{
  "name": "Cloudflare R2",
  "endpoint": "https://<account>.r2.cloudflarestorage.com",
  "region": "auto",
  "access_key": "...",
  "secret_key": "...",
  "bucket": "downloads",
  "default_prefix": "",
  "path_style": true,
  "use_tls": true,
  "metadata": {}
}
```

Requires a secret on creation. Returns `201` with the DTO (no secret).

### `PUT /api/s3/configs/{id}`

Same body. Omitting `secret_key` or sending `""` keeps the stored secret.

### `DELETE /api/s3/configs/{id}`

Refuses with `409` if an existing task references the configuration.

### `GET /api/s3/buckets?config_id=...`

Lists buckets visible to the configuration. Uses the default configuration when `config_id` is omitted.

### `POST /api/s3/test`

```json
{ "config_id": "default" }
```

or

```json
{ "config": { "...full configuration..." } }
```

Always returns `200` with `{ "ok": bool, "message": "...", "bucket_count": n, "latency_ms": n }`. The message classifies DNS, connection, timeout, credential, signature, permission, and bucket errors.

## System

### `GET /api/system/status`

Version, uptime, database health, task counts, active/queued counts, MEGA temporary usage, runtime limits, and MEGA status.

### `GET /api/system/mega/status`

Installed, server-running, logged-in, account, version, paths, and a human-readable message.

### `POST /api/system/mega/test`

Optional body `{ "url": "https://mega.nz/file/..." }`. Returns `{ ok, checks: [{ name, ok, detail }] }`.
