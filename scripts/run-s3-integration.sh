#!/usr/bin/env bash
set -euo pipefail

# Runs the S3 multipart integration test against a disposable S3-compatible
# server. Moto is used because it needs no credentials and validates the
# multipart request flow. For a real endpoint, set TEST_S3_* and run the test
# directly.
#
#   python3 -m pip install --user 'moto[server]'
#   ./scripts/run-s3-integration.sh

PORT="${MOTO_TEST_PORT:-19000}"
python3 -m moto.server -p "$PORT" >/tmp/fileuploader-moto.log 2>&1 &
PID=$!
cleanup() {
  kill "$PID" >/dev/null 2>&1 || true
}
trap cleanup EXIT

for _ in $(seq 1 60); do
  if curl -fsS "http://127.0.0.1:${PORT}/" >/dev/null 2>&1; then
    break
  fi
  sleep 0.5
done

TEST_S3_ENDPOINT="http://127.0.0.1:${PORT}" \
TEST_S3_REGION="us-east-1" \
TEST_S3_ACCESS_KEY="test" \
TEST_S3_SECRET_KEY="test" \
TEST_S3_BUCKET="downloads" \
TEST_S3_PATH_STYLE="true" \
cargo test --test s3_integration -- --nocapture
