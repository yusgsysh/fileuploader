# FileUploader

Self-hosted transfer manager that downloads a public HTTP(S) file or a MEGA share and streams it into any S3-compatible bucket. It is built with [Laravel for Rust](https://github.com/laravel/rust) (routing, sessions, authentication, validation, migrations, console, SSE) plus a small set of focused Rust services for streaming and object storage.

The rewrite keeps the original product: bounded-memory streaming, S3 multipart uploads, resume after a dropped HTTP connection, MEGAcmd downloads, a task queue, live progress, an S3/R2 settings UI, and a single administrator account.

## Features

- **True HTTP streaming.** A `reqwest` response stream feeds a fixed part buffer and a bounded channel; the whole file is never held in memory and is never written to disk first.
- **MEGA through the official tool.** `mega-get` downloads into an isolated per-task directory. No unofficial MEGA protocol, WebDAV, or FUSE implementation.
- **S3 multipart.** Create → UploadPart → Complete, with Abort on failure, part-level retries, configurable concurrency, and a final `HeadObject` size check.
- **S3 compatible.** Cloudflare R2, AWS S3, MinIO, Backblaze B2 S3 API, Wasabi, and other S3-compatible endpoints. Custom endpoint, path-style URLs, HTTPS, and per-configuration metadata.
- **Bounded back-pressure.** Part size, pending parts, download tasks, MEGA tasks, and upload concurrency all have hard limits.
- **Resume.** If an HTTP stream breaks, the downloader asks for the remaining byte range; if the server does not support `Range`, the task fails instead of faking progress.
- **Persistent tasks.** SQLite task history, cancel, retry, restart recovery, and a global queue limit.
- **Live progress.** Server-sent events carry download and upload speeds, percentages, ETA, stage, part state, and MEGA temporary-directory details.
- **Web UI.** React + TypeScript + Tailwind, responsive, with first-run setup, login, task creation, task list, task detail, diagnostics, and settings.
- **Security.** SSRF protection (redirect-by-redirect and at DNS resolution), path-traversal prevention, strict filename and object-key handling, JSON-only API bodies, secrets never echoed by the API, and no secrets in logs.
- **Deploy anywhere.** Multi-stage Docker/Podman build, non-root runtime, health checks, SIGTERM handling, GHCR publishing, amd64 by default and arm64 on releases.

## Architecture

```text
Browser (React SPA)
   │  JSON + session cookie + SSE
   ▼
Laravel for Rust
   ├─ routes / handlers / validation / auth / sessions / errors
   ├─ TaskManager ──► HTTP downloader (reqwest bytes_stream)
   │                     │ fixed part buffer
   │                     ▼ bounded mpsc
   │                  S3 multipart workers ──► aws-sdk-s3 ──► S3 / R2
   ├─ MEGA service ──► mega-get ──► isolated temp dir ──► same S3 engine
   └─ SQLite store (tasks, settings, S3 configurations, history)
```

| Path | Responsibility |
| --- | --- |
| `src/app.rs` | Laravel application configuration, services, middleware, ticks, errors |
| `src/routes/` | HTTP routes (web + stateless API) |
| `src/http/handlers/` | Auth, tasks, SSE, settings, S3, system diagnostics, SPA shell |
| `src/models/` | Laravel `User` model plus the domain DTOs and enums |
| `src/services/http.rs` | SSRF-safe request preparation, redirects, ranges, streaming |
| `src/services/s3.rs` | S3 client cache, multipart engine, retries, diagnostics |
| `src/services/mega.rs` | MEGAcmd lifecycle, `mega-get` process groups, temp-dir safety |
| `src/services/task_manager.rs` | Scheduling, concurrency gates, cancellation, recovery |
| `src/progress.rs` | Atomic progress, speed/ETA, SSE events, periodic persistence |
| `src/db.rs` | Narrow SQLite data-access layer for high-frequency task state |
| `frontend/` | React SPA source; the build is served from `public/` |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and the reasoning behind the data-access split. The engineering audit, known limitations, and the performance work are recorded in [docs/AUDIT.md](docs/AUDIT.md).

## Requirements

- Linux (the Docker image is the supported deployment)
- Rust 1.99+ for local builds (the container uses Rust 1.100)
- Node.js 22+ and npm for the frontend
- Docker Engine 24+ with Compose v2, or Podman 4+
- An S3-compatible bucket (configured in the UI or by environment variables)
- Optional: `mega-get` / `mega-cmd-server` from MEGAcmd for MEGA sources

## Quick start with Docker

```bash
cp .env.example .env
docker compose up -d --build
```

Open <http://localhost:8080>, create the administrator account, then add an S3 configuration under **Settings → S3 & R2**.

Health check and logs:

```bash
curl http://localhost:8080/healthz
docker compose ps
docker compose logs -f fileuploader
```

Data lives in the `fileuploader_data` volume (`/app/data`: SQLite, MEGA session) and the `fileuploader_mega_tmp` volume (`/app/tmp/mega`).

## Podman

```bash
cp .env.example .env
podman build --layers -f Containerfile -t fileuploader:local .
podman run -d --name fileuploader \
  -p 8080:8080 \
  --env-file .env \
  -v fileuploader-data:/app/data:U \
  -v fileuploader-mega-tmp:/app/tmp/mega:U \
  fileuploader:local
```

A rootless systemd Quadlet unit is available at [`deploy/systemd/user/fileuploader.container`](deploy/systemd/user/fileuploader.container). See [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Configuration

All runtime configuration is environment based. The important groups are:

| Variable | Default | Purpose |
| --- | --- | --- |
| `APP_KEY` | auto-generated | Encrypts cookies and sessions. The container creates `/app/data/app.key` on first start; set it explicitly to share a key. |
| `APP_URL` | `http://localhost:8080` | Optional public URL for absolute links; host trust is controlled by `TRUSTED_HOSTS` |
| `SERVER_HOST` / `SERVER_PORT` | `0.0.0.0` / `8080` | Listen address |
| `TRUSTED_HOSTS` | `*` | Accepted Host values; `*` works by IP or domain without `APP_URL` |
| `DATABASE_URL` | `sqlite://storage/app/database.sqlite` | SQLite file; the container uses `/app/data` |
| `SESSION_DRIVER` | `database` | Laravel session store |
| `S3_ENDPOINT`, `S3_REGION`, `S3_BUCKET`, `S3_ACCESS_KEY`, `S3_SECRET_KEY`, `S3_PATH_STYLE`, `S3_USE_TLS` | — | Optional first-run S3 configuration |
| `MEGA_HOME`, `MEGA_TEMP_DIR`, `MEGA_AUTO_START_SERVER` | — | MEGAcmd session and temporary files |
| `PART_SIZE_BYTES`, `UPLOAD_CONCURRENCY`, `MAX_PENDING_PARTS` | `16 MiB`, `2`, `2` | Multipart tuning |
| `MAX_HTTP_TASKS`, `MAX_MEGA_TASKS`, `MAX_QUEUED_TASKS` | `3`, `1`, `50` | Concurrency and queue limits |
| `MAX_FILE_BYTES`, `MAX_RETRIES`, `HTTP_TIMEOUT_SECS` | `100 GiB`, `3`, `30` | Transfer safety limits |

The complete list, with comments, is in [`.env.example`](.env.example). Transfer limits are also editable at runtime in the Web UI; the stored settings win over the initial environment defaults.

## Local development

```bash
cp .env.example .env
# For local use, set DATABASE_URL=sqlite://storage/app/database.sqlite?mode=rwc
mkdir -p storage/app public
cargo run -- migrate --force
cargo run
```

The backend listens on <http://127.0.0.1:8080>. Build and serve the frontend:

```bash
cd frontend
npm ci
npm run build
cp -r dist/* ../public/
```

For frontend hot reload, run `npm run dev` in `frontend/` (Vite proxies `/api` and `/healthz` to `127.0.0.1:8080`) and keep the Rust server running.

Quality gates:

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release --locked
```

## S3 and Cloudflare R2

1. Create a bucket and an S3 API token with object read/write permission.
2. In the UI open **Settings → S3 & R2 → Cloudflare R2** and enter:
   - Endpoint: `https://<ACCOUNT_ID>.r2.cloudflarestorage.com`
   - Region: `auto`
   - Path style: on
   - TLS: on
   - Bucket, Access Key ID, Secret Access Key
3. Click **Test** and save.

The `r2.dev` public development URL is not an S3 endpoint. Use the `*.r2.cloudflarestorage.com` endpoint.

Other examples:

| Service | Endpoint | Region | Path style |
| --- | --- | --- | --- |
| MinIO | `https://minio.example.com` | `us-east-1` | on |
| AWS S3 | empty | e.g. `us-east-1` | off |
| Backblaze B2 | `https://s3.<region>.backblazeb2.com` | `<region>` | off |

If a connection fails, the **Test** result distinguishes DNS, connection, timeout, credential, signature, and bucket errors. A DNS failure in a container is reported as a network problem, never as bad credentials. Access keys and secret keys are never logged.

## MEGA

Public share links work without an account. The backend runs:

```text
mega-get --ignore-quota-warn <share-link> <task-directory>
```

Arguments are passed as an array, never through a shell. Temporary files stay in `/app/tmp/mega/<task-id>/`; a successful upload removes them, a failed upload keeps them for a retry.

To use an account (protected content), log in once inside the container:

```bash
docker compose exec -u app -e HOME=/app/data/mega-home \
  fileuploader mega-login 'you@example.com' 'password'
```

The application never stores MEGA credentials. The session lives in `MEGA_HOME` on the data volume.

## API

The JSON API is documented in [docs/API.md](docs/API.md). Every endpoint uses the session cookie; browser writes also use Laravel's CSRF token (`X-XSRF-TOKEN`, URL-decoded from the `XSRF-TOKEN` cookie). Errors always use:

```json
{ "error": { "code": "not_found", "message": "Task not found" } }
```

Live progress is available at `GET /api/events` as server-sent events (`hello`, `task`, `deleted`, `resync`).

## Migrating from the old release

The new binary can import the previous SQLite database. Stop the old process, copy `fileuploader.db` somewhere safe, then:

```bash
docker compose exec -u app fileuploader \
  fileuploader:import-legacy --legacy=/app/data/legacy-fileuploader.db
```

Settings, S3 configurations, tasks, history, and the old PBKDF2 administrator account are copied idempotently. The first login with the old password upgrades it to Bcrypt.

## GitHub Actions and GHCR

- `.github/workflows/ci.yml`: formatting, Clippy, frontend build, tests, release build, container build.
- `.github/workflows/docker-publish.yml`: builds and pushes to `ghcr.io/yusgsysh/fileuploader` on `main`, with `latest`, branch, semver, and `sha-<commit>` tags. Pull requests build without pushing.

The workflow uses the repository `GITHUB_TOKEN` with `packages: write`.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| A request reports `no application encryption key` | The data volume is not writable, so `/app/data/app.key` could not be created; fix the volume permissions |
| `S3 Test` says DNS error | Container DNS/outbound network; this is not a credential problem. Try `getent hosts <endpoint-host>` in the container |
| `S3 Test` says 403 | Access key permissions, bucket policy, or region |
| Uploads abort at the first part | S3 endpoint must allow multipart upload; some proxies cap request size |
| MEGA tasks fail with "mega-get was not found" | MEGAcmd is missing; use the provided image or set `MEGA_GET_PATH` |
| Login returns 419 | Send the CSRF token; the bundled SPA does this automatically |
| Browser shows `400 Bad Request` / "host isn't trusted" | Remove the custom `TRUSTED_HOSTS` restriction, or add the host you use to `TRUSTED_HOSTS`; the default `*` accepts any host |
| Health check fails | `curl -v http://127.0.0.1:8080/healthz`; the check only verifies the process and SQLite |

## License

MIT. See [LICENSE](LICENSE).
