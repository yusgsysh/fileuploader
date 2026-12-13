# Deployment

## Image

The published image is `ghcr.io/yusgsysh/fileuploader:latest`. Tags are produced by
`.github/workflows/docker-publish.yml`: `latest` on `main`, branch and `sha-<commit>` tags, and
semver tags on releases (amd64 by default, arm64 on release tags).

The runtime listens on `0.0.0.0:8080`, runs as the unprivileged `app` user (UID 10001) under
`tini`, executes `fileuploader migrate --force` unless `RUN_MIGRATIONS=false`, then serves.

## Docker Compose

```bash
cp .env.example .env
docker compose up -d --build
docker compose ps
docker compose logs -f fileuploader
docker compose down
```

`docker-compose.yml` sets production defaults and keeps the `fileuploader_data` and
`fileuploader_mega_tmp` volumes. It passes `APP_KEY` through as empty by default; the entrypoint
generates `/app/data/app.key` on first start. Set a key explicitly to share one between replicas.

## Podman and systemd

```bash
podman build --layers -f Containerfile -t fileuploader:local .
podman run -d --name fileuploader \
  -p 8080:8080 \
  --env-file .env \
  -v fileuploader-data:/app/data:U \
  -v fileuploader-mega-tmp:/app/tmp/mega:U \
  fileuploader:local
```

On rootless Podman, `:U` relabels and owns the named volumes for the mapped user. Verify DNS and
egress inside the container before blaming S3 credentials:

```bash
podman exec fileuploader getent hosts <bucket-endpoint>
podman exec fileuploader curl -sS -o /dev/null -w '%{http_code}\n' https://<bucket-endpoint>/
```

For a rootless Quadlet service:

```bash
mkdir -p ~/.config/containers/systemd ~/.config/fileuploader
cp deploy/systemd/user/fileuploader.container ~/.config/containers/systemd/
cp .env.example ~/.config/fileuploader/fileuploader.env
# edit APP_KEY and S3 settings in ~/.config/fileuploader/fileuploader.env
systemctl --user daemon-reload
systemctl --user start fileuploader.service
loginctl enable-linger "$USER"
```

For a system-wide service use `deploy/systemd/system/fileuploader.container` and place the
environment file at `/etc/fileuploader/fileuploader.env`.

## Required configuration

[`.env.example`](.env.example) is the complete reference. The operational values are:

- **`APP_KEY`** — optional in the container; generated at `/app/data/app.key` on first start.
  Changing it invalidates sessions and encrypted cookies.
- **`TRUSTED_HOSTS`** — defaults to `*`, so the instance works by IP, LAN name, or domain. Set a
  comma-separated list in a hardened deployment.
- **`TRUSTED_PROXIES`** — defaults to `127.0.0.1,::1`. List the proxy address or CIDR when TLS
  terminates on another host; otherwise forwarded scheme/client-IP headers are stripped.
- **`DATABASE_URL`** — keep the SQLite file on the `/app/data` volume.
- **`SESSION_SECURE_COOKIE`** — `true` when served over HTTPS.

`APP_URL` is optional: the UI uses relative URLs. The Host header is trusted according to
`TRUSTED_HOSTS`.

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

Set `TRUSTED_PROXIES` to the proxy address (or its CIDR) so `X-Forwarded-Proto` is accepted and
HSTS is emitted. The application sets CSP, `X-Frame-Options: DENY`,
`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and a restrictive
`Permissions-Policy`.

## S3 / Cloudflare R2

Configure in the UI (recommended) or seed once with the `S3_*` variables in `.env.example`.
Seeding never overwrites an existing configuration.

For R2 use `https://<ACCOUNT_ID>.r2.cloudflarestorage.com`, region `auto`, path style on, TLS on.
For MinIO use `http://minio:9000` inside a Compose network (or the host URL) with path style. For
AWS S3 leave `S3_ENDPOINT` empty and use the real region with path style off.

The bucket policy must allow `s3:PutObject`, `s3:GetObject`, `s3:AbortMultipartUpload`,
`s3:ListBucket`, and multipart actions. `s3:ListAllMyBuckets` helps diagnostics but is not
required for transfers.

## MEGA

MEGAcmd is included in the image; public links need no login. For protected content:

```bash
docker compose exec -u app -e HOME=/app/data/mega-home \
  fileuploader mega-login 'you@example.com' 'password'
docker compose exec -u app -e HOME=/app/data/mega-home fileuploader mega-whoami
```

`MEGA_HOME` is persisted on `/app/data`; `MEGA_TEMP_DIR` is a separate volume so temporary
downloads do not fill the database volume. `MEGA_AUTO_START_SERVER=true` lets the application
manage `mega-cmd-server`.

## Migrating an existing installation

1. Stop the old container.
2. Back up the old `/app/data` volume or `fileuploader.db`.
3. Start the new image with the same `/app/data` volume.
4. Import a separate old database file:

```bash
docker compose exec -u app fileuploader \
  fileuploader:import-legacy --legacy=/app/data/fileuploader-legacy.db
```

The import is idempotent and never overwrites destination rows. Old PBKDF2 passwords are upgraded
to Bcrypt on first login. If the old database is the file the new version already opened, stop and
copy it first; the import refuses to attach the active database.

## Backups and sizing

Back up the `fileuploader_data` volume (SQLite and MEGA session). The MEGA temporary volume can be
recreated; failed tasks can be retried. A safe SQLite copy is taken while the container is stopped,
or with `sqlite3 fileuploader.db '.backup ...'` while it runs.

Memory is bounded by
`part_size × (max_pending_parts + upload_concurrency + 1) × (max_http_tasks + max_mega_tasks)`
plus the ~32 MiB idle process and HTTP/TLS buffers, not by file size. The defaults
(16 MiB parts, 1 pending, 1 upload, 2 HTTP + 1 MEGA task) use 144 MiB of transfer buffers
and fit a 256 MiB container. Compose sets `mem_limit: 256m`, `memswap_limit: 256m`,
`cpus: 2`, and `pids_limit: 256`. The server reads the container's cgroup memory limit
and reduces task concurrency and pipeline depth when the configured settings would exceed
it (for example, 64 MiB parts allow one transfer at a time). For files above ~155 GiB the
part size is raised automatically to stay below S3's 10,000-part limit; a very large
`MAX_FILE_BYTES` can therefore require more per-task memory, in which case raise the
container limit or lower the file limit. Increase
`PART_SIZE_BYTES` for very large files or slow S3 endpoints; decrease `MAX_PENDING_PARTS`
and `UPLOAD_CONCURRENCY` on smaller hosts. Existing installations keep the values stored
in the database, so change these in Settings rather than only in the environment; the
memory budget still clamps the effective concurrency.

## Troubleshooting

| Check | Command |
| --- | --- |
| Process health | `curl -v http://127.0.0.1:8080/healthz` |
| Liveness | `curl -v http://127.0.0.1:8080/up` |
| DNS | `docker exec fileuploader getent hosts <host>` |
| Egress | `docker exec fileuploader curl -I https://<host>` |
| S3 credentials | UI **Settings → S3 → Test** |
| MEGA | `/api/system/mega/status` or the UI test |
| Logs | `docker compose logs -f fileuploader` |

Application logs never include access keys, secret keys, signed requests, or MEGA share keys.
