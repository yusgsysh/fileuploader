# FileUploader

Self-hosted transfer service: download a public HTTP(S) file, a MEGA share, or a BitTorrent
magnet and stream it into an S3-compatible bucket. Rust backend
([Laravel for Rust](https://github.com/laravel/rust)) with a React SPA.

## Quick start (Docker)

```bash
cp .env.example .env
docker compose up -d --build
```

Open <http://localhost:8080>, create the administrator account, then add a bucket under
**Settings → S3 & R2**.

```bash
curl http://localhost:8080/healthz
docker compose logs -f fileuploader
```

## Configuration

Runtime configuration is environment-only. **[`.env.example`](.env.example) is the complete
reference**; do not duplicate it elsewhere. Transfer limits can also be edited at runtime in
Settings, and stored settings win over initial environment defaults.

`APP_KEY` is optional in the container: the entrypoint generates and persists
`/app/data/app.key` on first start. Set it explicitly to share one key. `TRUSTED_HOSTS` defaults to
`*`; `TRUSTED_PROXIES` defaults to loopback and must list the proxy address when TLS terminates on
another host.

## Local development

```bash
cp .env.example .env
mkdir -p storage/app public
cargo run -- migrate --force
cargo run
```

Build the SPA into `public/`:

```bash
cd frontend
npm ci
npm run build
cp -r dist/* ../public/
```

For frontend hot reload run `npm run dev` in `frontend/`; Vite proxies `/api` and `/healthz` to
`127.0.0.1:8080`.

The full quality gate is CI (`.github/workflows/ci.yml`): `cargo fmt --all --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, release build, and a
container build.

## S3 and Cloudflare R2

For R2 use `https://<ACCOUNT_ID>.r2.cloudflarestorage.com`, region `auto`, path style on, TLS on.
The `r2.dev` public development URL is not an S3 endpoint. MinIO usually uses path style; AWS S3
uses an empty endpoint and path style off.

The **Test** button distinguishes DNS, connection, timeout, credential, signature, and bucket
errors, and always reports a DNS failure as a network problem, never as bad credentials. S3
secrets are write-only through the API: responses expose `secret_set`, never the secret.

Completed tasks (including BitTorrent tasks) can be downloaded directly. The UI asks the backend for a temporary presigned
S3 GET link, or for a permanent public link when the configuration has a **public base URL**
(`S3_PUBLIC_BASE_URL` or Settings). The public base is an HTTP(S) URL — for example a CDN in
front of the bucket — and the object key is appended to it.

## MEGA

Public share links need no account. The backend runs `mega-get --ignore-quota-warn <link>
<task-directory>` with an argument array, never a shell. Temporary files stay in
`/app/tmp/mega/<task-id>/`; success removes them, a failed upload keeps them for a retry.

To use protected content, log in once inside the container:

```bash
docker compose exec -u app -e HOME=/app/data/mega-home \
  fileuploader mega-login 'you@example.com' 'password'
```

The application does not store MEGA credentials; the session lives in `MEGA_HOME` on the data
volume.

## BitTorrent

Submit a `magnet:?xt=urn:btih:...` URI or upload a `.torrent` file from the **新建传输任务** page
(or `/api/torrents` / `/api/torrents/upload`). Uploaded torrent bytes are stored in SQLite so
restarts and retries work without the original file. A single
long-running `librqbit` session downloads selected files into a dedicated temporary directory, then the
existing S3 multipart engine uploads each selected file. Metadata, file selection, pause state,
download/upload stages, attempts and history are persisted in SQLite; active torrent tasks are
requeued after a server restart and completed local files are reused when an upload retry is needed.

Torrent speed limits, peer limits, concurrency, listen/DHT ports, metadata timeout, a custom
seeding share ratio (S3 upload starts immediately after download, then the task keeps seeding
until the ratio is reached before completing and cleaning up; seeding progress is persisted so an
unfinished seeding task resumes automatically after a server restart), seeding timeout and post-upload
cleanup are configurable in Settings or with the `TORRENT_*` variables documented in `.env.example`. The container needs outbound TCP (peers/trackers), UDP (DHT/UDP trackers) and DNS;
publish only the configured TCP listen port and UDP DHT port when inbound peers are wanted. See
[`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md) for Podman, UFW and volume details.

## API

The contract is in [docs/API.md](docs/API.md). All routes are same-origin, authenticated with the
session cookie; browser writes also send Laravel's CSRF token (`XSRF-TOKEN` cookie, URL-decoded,
in `X-XSRF-TOKEN`). `/api/*` errors always use:

```json
{ "error": { "code": "not_found", "message": "Task not found" } }
```

Live progress is `GET /api/events` (SSE).

## Deployment, backup and migration

Volumes, Compose/Podman/systemd, backups, the legacy import, and troubleshooting are documented in
[docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Performance

The audit, the accepted changes and the reproducible benchmark are documented in
[docs/performance-audit.md](docs/performance-audit.md),
[docs/performance-optimization.md](docs/performance-optimization.md) and
[docs/performance-benchmark.md](docs/performance-benchmark.md). Measurements can be reproduced
with `scripts/benchmark.py`; complete Rust toolchain runs are in CI only.

## License

MIT. See [LICENSE](LICENSE).
