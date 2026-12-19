# API contract

All routes are same-origin. Authentication uses Laravel's session cookie; browser writes also
send the CSRF token from the `XSRF-TOKEN` cookie, URL-decoded, in `X-XSRF-TOKEN`. Request bodies
are JSON. Unknown `/api/*` routes return a JSON 404; other paths return the SPA shell.

Errors always use the stable envelope:

```json
{ "error": { "code": "not_found", "message": "Task not found" } }
```

Internal error text is replaced with `Internal server error`; only domain messages are shown.
Codes are `bad_request`, `unauthorized`, `forbidden`, `not_found`, `method_not_allowed`, `conflict`,
`page_expired`, `validation_error`, `too_many_requests`, `too_many_tasks`, `upstream_error`,
`service_unavailable`, and `internal_error`.

## Routes

| Method | Path | Auth | Purpose |
| --- | --- | --- | --- |
| `GET` | `/` | no | SPA shell (client-side routes share it) |
| `GET` | `/healthz` | no | Process + SQLite readiness; `200 {"status":"ok"}` or `503` |
| `GET` | `/up` | no | Laravel liveness, no database check |
| `GET` | `/api/version` | no | Application, framework, and build versions |
| `GET` | `/api/auth/status` | no | `setup_required`, `authenticated`, `username` |
| `POST` | `/api/auth/setup` | no | Create the sole account; `409` after the first |
| `POST` | `/api/auth/login` | no | `401` on failure, `429` when rate limited |
| `POST` | `/api/auth/logout` | no | Idempotent; safe when already signed out |
| `POST` | `/api/auth/password` | yes | Verify the current password, rotate, invalidate other sessions |
| `GET` | `/api/tasks` | yes | Newest first; `limit` is clamped to `1..=1000` (default 200) |
| `POST` | `/api/tasks` | yes | Create a transfer; `201` with the task DTO |
| `GET` | `/api/tasks/{id}` | yes | Task DTO plus `history[]` |
| `GET` | `/api/tasks/{id}/download` | yes | Download link for a completed task: `mode=presign` (default) or `public`, `expires` seconds |
| `DELETE` | `/api/tasks/{id}` | yes | Delete; abort an in-flight multipart upload, remove temp files; `204` |
| `POST` | `/api/tasks/{id}/cancel` | yes | Request cancellation |
| `POST` | `/api/tasks/{id}/retry` | yes | Requeue a failed/cancelled task |
| `GET` | `/api/torrents` | yes | Newest first; BitTorrent tasks with file-selection counts |
| `POST` | `/api/torrents` | yes | Add a Magnet URI task; `201` with the torrent task DTO |
| `POST` | `/api/torrents/upload` | yes | Upload a `.torrent` file (multipart field `torrent`, max 10 MiB); `201` with the torrent task DTO |
| `GET` | `/api/torrents/{id}` | yes | Torrent task DTO plus `files[]` and `history[]` |
| `POST` | `/api/torrents/{id}/pause` | yes | Pause a downloading torrent |
| `POST` | `/api/torrents/{id}/resume` | yes | Resume a paused torrent |
| `POST` | `/api/torrents/{id}/cancel` | yes | Request cancellation |
| `DELETE` | `/api/torrents/{id}` | yes | Delete a torrent task and its temp files; `204` |
| `GET` | `/api/torrents/{id}/files` | yes | Torrent file list with sizes and selection flags |
| `PUT` | `/api/torrents/{id}/files` | yes | Update file selection with `{"files":[0,2]}` |
| `GET` | `/api/events` | yes | Server-sent events |
| `GET` | `/api/settings` | yes | Full transfer settings |
| `PUT` | `/api/settings` | yes | Validate and persist settings |
| `GET` | `/api/s3/configs` | yes | Saved configurations, secrets redacted |
| `POST` | `/api/s3/configs` | yes | Create; a secret is required |
| `PUT` | `/api/s3/configs/{id}` | yes | Update; omit or empty `secret_key` keeps the stored secret |
| `DELETE` | `/api/s3/configs/{id}` | yes | `409` while a task references it |
| `GET` | `/api/s3/buckets` | yes | List buckets for a configuration (`config_id`, default config otherwise) |
| `POST` | `/api/s3/test` | yes | Connectivity test; always `200` with `{ok,message,bucket_count,latency_ms}` |
| `GET` | `/api/system/status` | yes | Version, uptime, task counts, MEGA/BitTorrent temp usage, runtime limits |
| `GET` | `/api/system/mega/status` | yes | MEGAcmd installation, server, login, paths |
| `POST` | `/api/system/mega/test` | yes | Optional `{url}`; returns `{ok,checks[]}` |

## Payload semantics

- `POST /api/tasks` accepts `url`, `source_type` (`auto`, `http`, `mega`), `s3_config_id`, `bucket`,
  `object_key`, `filename`, `user_agent`, `referer`, `cookie`, `headers`, `auth_username`,
  `auth_password`, and `allow_overwrite`. Missing destination fields fall back to the selected
  configuration and the response headers. URL safety, MEGA link shape, filename/object-key
  normalization, header limits, and the queue limit are validated before the task is stored.
- `AppSettings` in `src/models/mod.rs` defines the settings fields; `AppSettings::validate` is the
  single validator. Boundary values are tested in `tests/contract.rs`.
- `GET /api/s3/buckets` uses the default configuration when `config_id` is omitted.
- `GET /api/tasks/{id}/download` returns `{url, mode, filename, expires_at}`. `presign` signs a
  temporary S3 GET URL (1 hour by default; `expires` is clamped to 60 seconds..7 days) with an
  attachment filename. `public` builds a permanent URL from the S3 configuration's
  `public_base_url` and returns no `expires_at`. Multi-object (MEGA folder) tasks have no single
  presigned link; `public` returns the prefix URL.
- `POST /api/torrents` accepts `url` (a `magnet:?xt=urn:btih:...` URI), `s3_config_id`, `bucket`,
  `object_key`, `filename`, `allow_overwrite`, `paused`, and optional `selected_files` indices.
  Metadata resolution and downloading run in the background; poll `GET /api/torrents/{id}` or
  `GET /api/torrents/{id}/files` until files appear. Torrent tasks are also regular task rows,
  so they appear in `GET /api/tasks`, stream through `/api/events`, and use
  `POST /api/tasks/{id}/retry` after failure.
- `POST /api/torrents/upload` is `multipart/form-data` with the `.torrent` file in the `torrent`
  field (maximum 10 MiB) and the same optional destination/options fields as `POST /api/torrents`
  (`s3_config_id`, `bucket`, `object_key`, `filename`, `allow_overwrite`, `paused`). The uploaded
  bytes are validated and persisted in SQLite so restarts and retries do not require the original
  file; metadata and file selection become available through the task endpoints.
- `PUT /api/torrents/{id}/files` replaces the selection with non-empty file indices and returns
  the updated file list. Selection is rejected once uploading has started.
- `POST /api/s3/test` accepts `{"config_id":"default"}` or `{"config":{"...full configuration..."}}`.
- `GET /api/system/status` includes the runtime limits plus MEGA and BitTorrent temporary-directory usage;
  `GET /api/system/mega/status` includes a human-readable message.

## Live events

Authenticated SSE at `GET /api/events`:

- `hello` — `{ "time": "...", "version": "..." }`
- `task` — a full task DTO
- `deleted` — a task ID
- `resync` — a slow client fell behind; refresh the task list

Connections close on shutdown so browsers reconnect to the new instance.
