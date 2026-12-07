# FileUploader

Self-hosted transfer service: download a public HTTP(S) file or a MEGA share and stream it into
an S3-compatible bucket. Rust backend ([Laravel for Rust](https://github.com/laravel/rust)) with a
React SPA.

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

Data lives in the `fileuploader_data` volume (`/app/data`: SQLite, MEGA session, generated
`app.key`) and the `fileuploader_mega_tmp` volume (`/app/tmp/mega`).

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

## API

The contract is in [docs/API.md](docs/API.md). All routes are same-origin, authenticated with the
session cookie; browser writes also send Laravel's CSRF token (`XSRF-TOKEN` cookie, URL-decoded,
in `X-XSRF-TOKEN`). `/api/*` errors always use:

```json
{ "error": { "code": "not_found", "message": "Task not found" } }
```

Live progress is `GET /api/events` (SSE).

## Deployment and migration

See [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md). To import the pre-rewrite SQLite database, stop the
old process and run:

```bash
docker compose exec -u app fileuploader \
  fileuploader:import-legacy --legacy=/app/data/legacy-fileuploader.db
```

The import is idempotent and does not overwrite existing rows; an old PBKDF2 administrator
password is upgraded to Bcrypt on first login.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| `S3 Test` reports a DNS error | Container DNS/egress, not credentials: `getent hosts <endpoint-host>` |
| `S3 Test` reports 403 | Access key permissions, bucket policy, or region |
| Upload aborts at the first part | The endpoint/proxy must allow multipart upload |
| MEGA task says `mega-get was not found` | MEGAcmd is missing; use the image or set `MEGA_GET_PATH` |
| Login returns 419 | Send the CSRF token; the bundled SPA does this |
| `400 Bad Request` / untrusted host | Relax or extend `TRUSTED_HOSTS` |
| Health check fails | `curl -v http://127.0.0.1:8080/healthz`; it checks the process and SQLite |

## License

MIT. See [LICENSE](LICENSE).
