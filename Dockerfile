# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# Frontend build
# ---------------------------------------------------------------------------
FROM node:24-bookworm-slim AS frontend
WORKDIR /build/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

# ---------------------------------------------------------------------------
# Rust release build
# ---------------------------------------------------------------------------
FROM rust:1.100-bookworm AS backend
RUN apt-get update \
    && apt-get install -y --no-install-recommends cmake perl pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
ENV CARGO_NET_RETRY=5 \
    CARGO_HTTP_TIMEOUT=60
COPY Cargo.toml Cargo.lock build.rs ./
# Warm the dependency graph. The dummy crate uses none of the dependencies, so
# silence cargo's unused-dependency lint for this layer only.
RUN mkdir -p src database/migrations database/schema \
    && cp Cargo.toml Cargo.toml.warmup \
    && printf '\n[lints.cargo]\nunused_dependencies = "allow"\n' >> Cargo.toml \
    && printf 'fn main() {}\n' > src/main.rs \
    && printf 'pub fn placeholder() {}\n' > src/lib.rs \
    && cargo build --release --locked \
    && mv Cargo.toml.warmup Cargo.toml \
    && rm -rf src
COPY src ./src
COPY database ./database
RUN cargo clean -p fileuploader --release \
    && find src -name '*.rs' -exec touch {} + \
    && cargo build --release --locked

# ---------------------------------------------------------------------------
# Runtime: Debian 12 + official MEGAcmd package
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime
ARG DEBIAN_FRONTEND=noninteractive

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        fuse \
        gnupg \
        libfuse2 \
        procps \
        tini \
        tzdata \
    && mkdir -p /etc/apt/keyrings \
    && curl -fsSL https://mega.nz/keys/MEGA_signing.key \
        | gpg --dearmor -o /etc/apt/keyrings/meganz-archive-keyring.gpg \
    && printf '%s\n' \
        'deb [signed-by=/etc/apt/keyrings/meganz-archive-keyring.gpg] https://mega.nz/linux/repo/Debian_12/ ./' \
        > /etc/apt/sources.list.d/mega.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends megacmd \
    && rm -rf /var/lib/apt/lists/* \
    && test -x /usr/bin/mega-get \
    && test -x /usr/bin/mega-cmd-server

RUN groupadd --gid 10001 app \
    && useradd --uid 10001 --gid app --create-home --shell /usr/sbin/nologin app \
    && mkdir -p /app/data /app/tmp/mega /app/tmp/torrent /app/public /app/storage/app /app/storage/logs /app/data/mega-home \
    && chown -R app:app /app

WORKDIR /app
COPY --from=backend /build/target/release/fileuploader /usr/local/bin/fileuploader
COPY --from=frontend /build/frontend/dist /app/public
COPY docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN chmod 0755 /usr/local/bin/docker-entrypoint.sh

ENV APP_ENV=production \
    APP_DEBUG=false \
    APP_URL=http://localhost:8080 \
    SERVER_HOST=0.0.0.0 \
    SERVER_PORT=8080 \
    SERVER_SHUTDOWN_TIMEOUT=30 \
    DB_CONNECTION=sqlite \
    DATABASE_URL=sqlite:///app/data/fileuploader.db?mode=rwc&journal_mode=wal&synchronous=normal \
    SESSION_DRIVER=database \
    CACHE_STORE=memory \
    QUEUE_CONNECTION=sync \
    BROADCAST_CONNECTION=discard \
    FEATURE_STORE=memory \
    WORKFLOW_STORE=memory \
    MEGA_HOME=/app/data/mega-home \
    MEGA_TEMP_DIR=/app/tmp/mega \
    MEGA_AUTO_START_SERVER=true \
    TORRENT_TEMP_DIR=/app/tmp/torrent \
    TORRENT_LISTEN_PORT=6881 \
    TORRENT_DHT_PORT=6881 \
    RUN_MIGRATIONS=true \
    RUST_LOG=info,aws_config=warn,aws_smithy_runtime=warn,hyper=warn \
    MIMALLOC_ARENA_EAGER_COMMIT=0

# mimalloc's default arena policy eagerly commits 4 MiB segments per thread.
# On a mostly idle server that is ~16 MiB of resident anonymous memory for no
# work; committing on demand lowers idle RSS. The Performance workflow checks
# that load throughput does not regress. See docs/performance-benchmark.md.

LABEL org.opencontainers.image.title="FileUploader" \
      org.opencontainers.image.description="Self-hosted streaming HTTP/MEGA/BitTorrent downloader with S3 multipart upload, built with Laravel for Rust" \
      org.opencontainers.image.source="https://github.com/yusgsysh/fileuploader" \
      org.opencontainers.image.licenses=MIT

USER app
EXPOSE 8080 6881/tcp 6881/udp

HEALTHCHECK --interval=20s --timeout=5s --start-period=25s --retries=5 \
    CMD curl -fsS http://127.0.0.1:8080/healthz || exit 1

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/docker-entrypoint.sh"]
CMD ["serve"]
