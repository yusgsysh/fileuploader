# Deployment

## Image

The published image is:

```text
ghcr.io/yusgsysh/fileuploader:latest
```

Tags produced by CI: `latest` on `main`, `sha-<commit>`, branch names, and semver tags on `v*.*.*` releases. Use `linux/amd64` by default; release tags also build `linux/arm64`.

The image is multi-stage:

1. Node 24 builds the SPA.
2. Rust 1.100 builds the release binary, with migrations embedded.
3. Debian 12 runtime installs the official MEGAcmd package, creates an unprivileged `app` user (UID 10001), and drops privileges.

The container listens on `0.0.0.0:8080`, runs `tini`, executes `fileuploader migrate --force` on start (unless `RUN_MIGRATIONS=false`), then `fileuploader serve`.

## Docker Compose

```bash
cp .env.example .env
docker compose up -d --build
```

`compose.yaml`/`docker-compose.yml` sets the production defaults and requires `APP_KEY` (`${APP_KEY:?}`). It publishes `${APP_PORT:-8080}:8080`, keeps `fileuploader_data` and `fileuploader_mega_tmp`, sets `no-new-privileges`, and gives the process 40 seconds to stop.

Useful commands:

```bash
docker compose ps
docker compose logs -f fileuploader
docker compose exec -u app fileuploader fileuploader:import-legacy --legacy=/app/data/legacy.db
docker compose down
```

## Podman

```bash
podman build --layers -f Containerfile -t fileuploader:local .
podman run -d --name fileuploader \
  -p 8080:8080 \
  --env-file .env \
  -v fileuploader-data:/app/data:U \
  -v fileuploader-mega-tmp:/app/tmp/mega:U \
  fileuploader:local
```

`Containerfile` mirrors the `Dockerfile`; use `.containerignore` for Podman. On rootless Podman, named volumes with `:U` are relabeled and owned by the mapped user. If the container needs outbound S3 access, verify DNS inside the container first:

```bash
podman exec fileuploader getent hosts <bucket-endpoint>
podman exec fileuploader curl -sS -o /dev/null -w '%{http_code}\n' https://<bucket-endpoint>/
```

A DNS or egress failure is a network problem, not an S3 credential problem. The UI's **Test** button says so explicitly.

### Rootless systemd (Quadlet)

```bash
mkdir -p ~/.config/containers/systemd ~/.config/fileuploader
cp deploy/systemd/user/fileuploader.container ~/.config/containers/systemd/
cp .env.example ~/.config/fileuploader/fileuploader.env
# edit APP_KEY and S3 settings in ~/.config/fileuploader/fileuploader.env
systemctl --user daemon-reload
systemctl --user start fileuploader.service
systemctl --user status fileuploader.service
loginctl enable-linger "$USER"
```

For a system-wide service use `deploy/systemd/system/fileuploader.container` and place the environment file at `/etc/fileuploader/fileuploader.env`.

## Required configuration

| Variable | Notes |
| --- | --- |
| `APP_KEY` | Optional in the container: generated on first start at `/app/data/app.key`. Set it explicitly to share a key between instances. Changing it invalidates sessions and encrypted cookies. |
| `APP_URL` | Optional. Used for absolute URL generation; host trust is controlled by `TRUSTED_HOSTS`, which defaults to `*`. |
| `SERVER_HOST` / `SERVER_PORT` | `0.0.0.0` / `8080` in containers. |
| `DATABASE_URL` | Keep it on the `/app/data` volume. |
| `SESSION_SECURE_COOKIE` | Set `true` when served over HTTPS. |
| `SESSION_SAME_SITE` | `lax` by default; `strict` is stricter but can surprise external links. |

If the application is behind a TLS-terminating proxy, set the proxy network in `src/app.rs` with `middleware.trust_proxies([...])`, or trust the immediate proxy with `"*"` when it is the only hop. Without this, generated URLs and `request.ip()` see the proxy.

The Host header is accepted from any host by default (`TRUSTED_HOSTS=*`), so the instance works by IP, LAN name, or domain without changing `APP_URL`. In a hardened deployment, set `TRUSTED_HOSTS` to a comma-separated list such as `app.example.com,*.example.com`.

## Reverse proxy

Expose only port 8080 and terminate TLS at the proxy. Keep SSE unbuffered:

```nginx
location /api/events {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Connection '';
    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 1h;
}

location / {
    proxy_pass http://127.0.0.1:8080;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}
```

The application sets CSP, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and a restrictive Permissions-Policy.

## S3 / Cloudflare R2

Configure in the UI (recommended) or seed once with `S3_*` environment variables. Seeding never overwrites an existing configuration.

For R2:

```dotenv
S3_ENDPOINT=https://<ACCOUNT_ID>.r2.cloudflarestorage.com
S3_REGION=auto
S3_PATH_STYLE=true
S3_USE_TLS=true
S3_BUCKET=downloads
S3_ACCESS_KEY=...
S3_SECRET_KEY=...
```

For MinIO use `http://minio:9000` inside a Compose network (or the host URL) with path style. For AWS S3 leave `S3_ENDPOINT` empty and use the real region with path style off.

The bucket policy must allow `s3:PutObject`, `s3:GetObject`, `s3:AbortMultipartUpload`, `s3:ListBucket`, and multipart actions. The test lists buckets, so `s3:ListAllMyBuckets` is useful for diagnostics but not required for transfers.

## MEGA

MEGAcmd is included in the image. Public links need no login. To use protected content:

```bash
docker compose exec -u app -e HOME=/app/data/mega-home \
  fileuploader mega-login 'you@example.com' 'password'
docker compose exec -u app -e HOME=/app/data/mega-home fileuploader mega-whoami
```

`MEGA_HOME` is persisted on `/app/data`; `MEGA_TEMP_DIR` is a separate volume so large temporary downloads do not fill the database volume. `MEGA_AUTO_START_SERVER=true` lets the application manage `mega-cmd-server`; set it to `false` only when you manage the server yourself.

## Migrating an existing installation

1. Stop the old container (`docker compose down`).
2. Back up the old `/app/data` volume or `fileuploader.db`.
3. Start the new image with the same `/app/data` volume.
4. Import the old database (if it is a separate file):

```bash
docker compose exec -u app fileuploader \
  fileuploader:import-legacy --legacy=/app/data/fileuploader-legacy.db
```

The import is idempotent and copies settings, S3 configurations, tasks, history, and the old administrator account. Old PBKDF2 passwords are upgraded to Bcrypt on first login. Existing S3 records are not overwritten.

If the old database is the same file the new version already opened, stop and copy it first; the import refuses to attach the active database.

## Backups

Back up the `fileuploader_data` volume (SQLite database and MEGA session). The MEGA temporary volume can be recreated; failed tasks can be retried. A safe SQLite backup is a copy taken while the container is stopped, or `sqlite3 fileuploader.db '.backup ...'` with the application running.

## Resource sizing

Defaults are conservative:

- Memory is bounded by `part_size × (max_pending_parts + upload_concurrency)` plus a per-task buffer, not by file size.
- Compose sets `mem_limit: 1g`, `cpus: 2`, and `pids_limit: 256`.
- Increase `PART_SIZE_BYTES` for very large files and slow S3 endpoints; decrease `MAX_PENDING_PARTS`/`UPLOAD_CONCURRENCY` for low-memory hosts.

## Troubleshooting

| Check | Command |
| --- | --- |
| Process health | `curl -v http://127.0.0.1:8080/healthz` |
| Liveness | `curl -v http://127.0.0.1:8080/up` |
| DNS | `docker exec fileuploader getent hosts <host>` |
| Egress | `docker exec fileuploader curl -I https://<host>` |
| S3 credentials | UI **Settings → S3 → Test** |
| MEGA | `curl /api/system/mega/status` or the UI test |
| Logs | `docker compose logs -f fileuploader` |

The application logs never include access keys, secret keys, signed requests, or MEGA share keys.
