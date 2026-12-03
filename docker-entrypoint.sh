#!/bin/sh
set -eu

# The binary embeds its migrations; running them before the server starts keeps
# a fresh volume ready and is idempotent on an existing one.
if [ "${RUN_MIGRATIONS:-true}" = "true" ]; then
    /usr/local/bin/fileuploader migrate --force
fi

exec /usr/local/bin/fileuploader "$@"
