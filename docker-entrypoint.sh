#!/bin/sh
set -eu

DB_URL="${DATABASE_URL:-sqlite:///app/data/fileuploader.db}"

# SQLite needs a writable directory and an existing file. Laravel's driver only
# creates the file when the URL carries `mode=rwc`, and an old deployment may
# override DATABASE_URL without it. Normalize the URL and fail with an explicit
# permission message instead of a bare "unable to open database file".
case "$DB_URL" in
    sqlite://*)
        DB_PATH="${DB_URL#sqlite://}"
        DB_PATH="${DB_PATH%%\?*}"
        DB_DIR="$(dirname "$DB_PATH")"
        mkdir -p "$DB_DIR" 2>/dev/null || true

        case "$DB_URL" in
            *mode=rwc*) ;;
            *\?*) DB_URL="${DB_URL}&mode=rwc" ;;
            *) DB_URL="${DB_URL}?mode=rwc" ;;
        esac
        export DATABASE_URL="$DB_URL"

        if [ ! -d "$DB_DIR" ] || [ ! -w "$DB_DIR" ]; then
            echo "ERROR: SQLite directory $DB_DIR is not writable by uid $(id -u) gid $(id -g)." >&2
            ls -ld "$DB_DIR" >&2 2>/dev/null || true
            echo "Fix on the host: podman unshare chown -R $(id -u):$(id -g) <volume-mountpoint>" >&2
            exit 1
        fi

        if [ -e "$DB_PATH" ] && [ ! -w "$DB_PATH" ]; then
            echo "ERROR: SQLite database $DB_PATH is not writable by uid $(id -u) gid $(id -g)." >&2
            ls -l "$DB_PATH" >&2 2>/dev/null || true
            echo "Fix on the host: podman unshare chown -R $(id -u):$(id -g) <volume-mountpoint>" >&2
            exit 1
        fi

        if [ ! -e "$DB_PATH" ]; then
            : > "$DB_PATH" || {
                echo "ERROR: cannot create the SQLite database at $DB_PATH" >&2
                exit 1
            }
        fi
        ;;
esac

# A stable APP_KEY encrypts session cookies. Generate one on first start and
# keep it on the data volume, so a fresh deployment needs no manual setup and a
# restart keeps existing sessions valid.
if [ -z "${APP_KEY:-}" ]; then
    APP_KEY_FILE="${APP_KEY_FILE:-/app/data/app.key}"
    if [ -s "$APP_KEY_FILE" ]; then
        APP_KEY="$(cat "$APP_KEY_FILE")"
    else
        APP_KEY="base64:$(head -c 32 /dev/urandom | base64 | tr -d '\n')"
        (umask 077; printf '%s\n' "$APP_KEY" > "$APP_KEY_FILE") || {
            echo "ERROR: cannot create the application key at $APP_KEY_FILE" >&2
            exit 1
        }
        echo "Generated APP_KEY in $APP_KEY_FILE"
    fi
    export APP_KEY
fi

# The binary embeds its migrations; running them before the server starts keeps
# a fresh volume ready and is idempotent on an existing one.
if [ "${RUN_MIGRATIONS:-true}" = "true" ]; then
    /usr/local/bin/fileuploader migrate --force
fi

exec /usr/local/bin/fileuploader "$@"
