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

# The binary embeds its migrations; running them before the server starts keeps
# a fresh volume ready and is idempotent on an existing one.
if [ "${RUN_MIGRATIONS:-true}" = "true" ]; then
    /usr/local/bin/fileuploader migrate --force
fi

exec /usr/local/bin/fileuploader "$@"
