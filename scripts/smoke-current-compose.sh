#!/usr/bin/env bash
# M19 production Compose smoke test for current-source images and overlays.
#
# Usage:
#   CLOUDFILE_IMAGE_REPO=ghcr.io/1910965005 CLOUDFILE_VERSION=ci \
#     scripts/smoke-current-compose.sh MODE
#
# Modes:
#   source             base compose + http + build overlay (edge limits off)
#   source-edge        current-source HTTP stack with all edge limiter classes on
#   external-db        external PostgreSQL + bundled RustFS + Redis overlay
#   external-s3        bundled PostgreSQL + external S3(RustFS) + Redis overlay
#   external-combined  external PostgreSQL + external S3(RustFS) + Redis overlay
set -euo pipefail

mode="${1:-}"
case "$mode" in
  source|source-edge|external-db|external-s3|external-combined) ;;
  *)
    echo "usage: $0 source|source-edge|external-db|external-s3|external-combined" >&2
    exit 2
    ;;
esac

version="${CLOUDFILE_VERSION:-ci}"
image_repo="${CLOUDFILE_IMAGE_REPO:-ghcr.io/1910965005}"
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
compose_dir="$repo_root/deploy/compose"
project="cloudfile-m19-${mode//-/_}-$(date +%s)-$$"
tmp="$(mktemp -d)"
env_file="$tmp/.env"
network_override="$tmp/external-network.yaml"
body_file="$tmp/body"
headers_file="$tmp/headers"
cookie="$tmp/cookie"
upload_file="$tmp/upload.bin"
download_file="$tmp/download.bin"
external_network="${project}-external"
external_pg="${project}-pg"
external_rustfs="${project}-rustfs"
external=0
compose=()

case "$mode" in
  source) http_port="${CLOUDFILE_HTTP_PORT:-18081}" ;;
  source-edge) http_port="${CLOUDFILE_HTTP_PORT:-18082}" ;;
  external-db) http_port="${CLOUDFILE_HTTP_PORT:-18083}"; external=1 ;;
  external-s3) http_port="${CLOUDFILE_HTTP_PORT:-18084}"; external=1 ;;
  external-combined) http_port="${CLOUDFILE_HTTP_PORT:-18085}"; external=1 ;;
esac
base_url="http://127.0.0.1:${http_port}"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

cleanup() {
  local status=$?
  trap - EXIT
  if [ "$status" -ne 0 ]; then
    echo "--- current-source compose smoke failed (mode=$mode) ---" >&2
    if [ "${#compose[@]}" -gt 0 ]; then
      "${compose[@]}" ps >&2 || true
      "${compose[@]}" logs --no-color --tail=140 >&2 || true
    fi
    if [ "$external" -eq 1 ]; then
      docker logs "$external_pg" >&2 2>&1 | tail -40 || true
      docker logs "$external_rustfs" >&2 2>&1 | tail -40 || true
    fi
  fi
  if [ "${#compose[@]}" -gt 0 ]; then
    "${compose[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
  fi
  docker rm -f "$external_pg" "$external_rustfs" >/dev/null 2>&1 || true
  docker network rm "$external_network" >/dev/null 2>&1 || true
  rm -rf "$tmp"
  exit "$status"
}
trap cleanup EXIT

json_value() {
  python3 - "$1" "$2" <<'PY'
import json
import sys

data = json.load(open(sys.argv[1], encoding="utf-8"))
current = data
for part in sys.argv[2].split("."):
    if isinstance(current, list):
        current = current[int(part)]
    else:
        current = current[part]
print(json.dumps(current) if isinstance(current, (dict, list)) else current)
PY
}

expect_status() {
  local expected="$1"
  shift
  local actual
  actual="$(curl -sS -o "$body_file" -w '%{http_code}' "$@" || true)"
  if [ "$actual" != "$expected" ]; then
    echo "request: curl $*" >&2
    cat "$body_file" >&2 || true
    fail "expected HTTP $expected, got $actual"
  fi
}

if [ "$external" -eq 1 ]; then
  docker network create "$external_network" >/dev/null
  docker run -d \
    --name "$external_pg" \
    --network "$external_network" \
    --network-alias external-postgres \
    -e POSTGRES_USER=cloudfile \
    -e POSTGRES_PASSWORD=external-db-password-0123456789 \
    -e POSTGRES_DB=cloudfile \
    postgres:18.6 >/dev/null
  docker run -d \
    --name "$external_rustfs" \
    --network "$external_network" \
    --network-alias external-rustfs \
    -e RUSTFS_ACCESS_KEY=external-s3-access \
    -e RUSTFS_SECRET_KEY=external-s3-secret-0123456789 \
    -e RUSTFS_ADDRESS=:9000 \
    -e RUSTFS_CONSOLE_ENABLE=false \
    -e RUSTFS_OBS_LOGGER_LEVEL=warn \
    rustfs/rustfs:1.1.0 >/dev/null

  pg_ready=0
  for _ in $(seq 1 60); do
    if docker exec "$external_pg" pg_isready -U cloudfile -d cloudfile >/dev/null 2>&1; then
      pg_ready=1
      break
    fi
    sleep 1
  done
  [ "$pg_ready" = "1" ] || fail "external PostgreSQL did not become ready"

  s3_ready=0
  for _ in $(seq 1 60); do
    if docker exec "$external_rustfs" curl -fsS http://127.0.0.1:9000/health >/dev/null 2>&1; then
      s3_ready=1
      break
    fi
    sleep 1
  done
  [ "$s3_ready" = "1" ] || fail "external RustFS did not become ready"

  cat >"$network_override" <<EOF
networks:
  external-test:
    external: true
    name: ${external_network}
services:
  api:
    networks:
      default: {}
      external-test: {}
  worker:
    networks:
      default: {}
      external-test: {}
  worker-copy:
    networks:
      default: {}
      external-test: {}
  worker-scan:
    networks:
      default: {}
      external-test: {}
  dav:
    networks:
      default: {}
      external-test: {}
  preview-worker:
    networks:
      default: {}
      external-test: {}
EOF
fi

cat >"$env_file" <<EOF
CLOUDFILE_IMAGE_REPO=${image_repo}
CLOUDFILE_VERSION=${version}
CLOUDFILE_WEB_BASE_URL=${base_url}
CLOUDFILE_COOKIE_SECURE=false
CLOUDFILE_HTTP_BIND=127.0.0.1
CLOUDFILE_HTTP_PORT=${http_port}
POSTGRES_USER=cloudfile
POSTGRES_PASSWORD=smoke-db-password-0123456789
POSTGRES_DB=cloudfile
RUSTFS_ACCESS_KEY=cloudfile-smoke
RUSTFS_SECRET_KEY=smoke-storage-secret-0123456789
CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME=admin
CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD=smoke-admin-password-0123456789
CLOUDFILE_BOOTSTRAP_TENANT_SLUG=default
CLOUDFILE_BOOTSTRAP_TENANT_NAME=Default tenant
CLOUDFILE_TOTP_ENABLED=true
CLOUDFILE_TOTP_ENCRYPTION_KEY=Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=
CLOUDFILE_TOTP_ISSUER=cloudfile
CLOUDFILE_TOTP_WINDOW=1
EOF

if [ "$external" -eq 1 ]; then
  cat >>"$env_file" <<EOF
CLOUDFILE_DATABASE_URL=postgres://cloudfile:external-db-password-0123456789@external-postgres:5432/cloudfile?sslmode=disable
CLOUDFILE_S3_ENDPOINT=http://external-rustfs:9000
CLOUDFILE_S3_PUBLIC_ENDPOINT=http://external-rustfs:9000
CLOUDFILE_S3_BUCKET=cloudfile
CLOUDFILE_S3_ACCESS_KEY_ID=external-s3-access
CLOUDFILE_S3_SECRET_ACCESS_KEY=external-s3-secret-0123456789
CLOUDFILE_S3_FORCE_PATH_STYLE=true
CLOUDFILE_S3_REGION=us-east-1
REDIS_PASSWORD=smoke-redis-password-0123456789
EOF
fi

if [ "$mode" = "source-edge" ]; then
  cat >>"$env_file" <<'EOF'
CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true
CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=100
CLOUDFILE_EDGE_API_RATE_LIMIT_BURST=200
CLOUDFILE_EDGE_AUTH_RATE_LIMIT_ENABLED=true
CLOUDFILE_EDGE_AUTH_RATE_LIMIT_PER_SECOND=50
CLOUDFILE_EDGE_AUTH_RATE_LIMIT_BURST=100
CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_ENABLED=true
CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_PER_SECOND=100
CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_BURST=200
CLOUDFILE_EDGE_DAV_RATE_LIMIT_ENABLED=true
CLOUDFILE_EDGE_DAV_RATE_LIMIT_PER_SECOND=100
CLOUDFILE_EDGE_DAV_RATE_LIMIT_BURST=200
CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED=true
CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_KBPS=256
CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_AFTER_KB=8
CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=true
CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS=256
CLOUDFILE_EDGE_DAV_BANDWIDTH_AFTER_KB=8
EOF
fi

cd "$compose_dir"
if [ "$external" -eq 1 ]; then
  compose_files=(-f compose.http.yaml -f compose.redis.yaml -f "$network_override")
  case "$mode" in
    external-db) compose_files+=(-f compose.external-db.yaml) ;;
    external-s3) compose_files+=(-f compose.external-s3.yaml) ;;
    external-combined)
      compose_files+=(-f compose.external-db.yaml -f compose.external-s3.yaml)
      ;;
  esac
else
  compose_files=(-f compose.http.yaml -f compose.build.yaml)
fi
# Strip inherited values so --env-file strictly controls this isolated stack.
compose_env=(env)
while IFS= read -r env_name; do
  case "$env_name" in
    CLOUDFILE_*|DATABASE_URL|REDIS_PASSWORD|POSTGRES_*|RUSTFS_*|AWS_EC2_METADATA_DISABLED)
      compose_env+=(-u "$env_name")
      ;;
  esac
done < <(compgen -e)
compose=("${compose_env[@]}" docker compose -p "$project" -f compose.yaml "${compose_files[@]}" --env-file "$env_file")

echo "Starting current-source Compose smoke ($mode) at ${base_url}"
"${compose[@]}" up -d

if [ "$mode" = "source-edge" ]; then
  edge_http="$("${compose[@]}" exec -T web cat /etc/nginx/edge/http.inc)"
  echo "$edge_http" | grep -q 'zone=edge_download_req:' || fail "edge download zone missing in web container"
  echo "$edge_http" | grep -q 'zone=edge_dav_req:' || fail "edge DAV zone missing in web container"
  "${compose[@]}" exec -T web grep -q 'limit_rate 256k;' /etc/nginx/edge/bandwidth-download.inc \
    || fail "edge download bandwidth config missing in web container"
fi

ready=0
for _ in $(seq 1 120); do
  if curl -fsS "$base_url/readyz" -o "$body_file" 2>/dev/null; then
    ready=1
    break
  fi
  sleep 2
done
[ "$ready" = "1" ] || fail "stack did not become ready at $base_url/readyz"
grep -q '"status":"ready"' "$body_file" || fail "readiness body missing ready"
grep -q '"database":"ok"' "$body_file" || fail "readiness database not ok"
grep -q '"storage":"ok"' "$body_file" || fail "readiness storage not ok"
"${compose[@]}" exec -T api cloudfile config check --role api --json >"$tmp/config-check.json" \
  || {
    cat "$tmp/config-check.json" >&2 || true
    fail "configuration check failed in api container"
  }
grep -q '"ok": true' "$tmp/config-check.json" || fail "configuration check not ok"

if [ "$external" -eq 1 ]; then
  if [ -n "$("${compose[@]}" ps -q postgres 2>/dev/null || true)" ]; then
    case "$mode" in
      external-db|external-combined) fail "bundled postgres started despite external-db overlay" ;;
    esac
  else
    case "$mode" in
      external-s3) fail "bundled postgres missing in external-s3 mode" ;;
    esac
  fi
  if [ -n "$("${compose[@]}" ps -q rustfs 2>/dev/null || true)" ]; then
    case "$mode" in
      external-s3|external-combined) fail "bundled rustfs started despite external-s3 overlay" ;;
    esac
  else
    case "$mode" in
      external-db) fail "bundled rustfs missing in external-db mode" ;;
    esac
  fi
  [ -n "$("${compose[@]}" ps -q redis 2>/dev/null || true)" ] || fail "Redis overlay service not started"
  "${compose[@]}" exec -T redis redis-cli --no-auth-warning -a smoke-redis-password-0123456789 ping \
    | grep -q PONG || fail "Redis overlay did not respond to authenticated PING"
  if [ "$mode" = "external-db" ] || [ "$mode" = "external-combined" ]; then
    migrated="$(docker exec "$external_pg" psql -U cloudfile -d cloudfile -tAc \
      "SELECT to_regclass('public.app_user') IS NOT NULL")"
    [ "$migrated" = "t" ] || fail "external PostgreSQL migrations were not applied"
  fi
fi

curl -fsS "$base_url/api/v1/system/info" -o "$body_file"
grep -q '"name":"cloudfile"' "$body_file" || fail "system info name mismatch"
curl -fsS "$base_url/api/v1/system/capabilities" -o "$body_file"
grep -q '"totpEnabled":true' "$body_file" || fail "TOTP capability missing"
grep -q '"totpConfigured":true' "$body_file" || fail "TOTP configured capability missing"
if [ "$external" -eq 1 ]; then
  grep -q '"rateLimitBackend":"redis"' "$body_file" || fail "Redis rate-limit backend not reported"
else
  grep -q '"rateLimitBackend":"memory"' "$body_file" || fail "memory rate-limit backend not reported"
fi

curl -fsS -c "$cookie" -H 'content-type: application/json' \
  -d '{"username":"admin","password":"smoke-admin-password-0123456789"}' \
  "$base_url/api/v1/auth/local/login" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file" || fail "local login failed"
curl -fsS -b "$cookie" "$base_url/api/v1/auth/me" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file" || fail "auth/me failed"
curl -fsS -b "$cookie" "$base_url/api/v1/auth/sessions" -o "$body_file"
grep -q '"current":true' "$body_file" || fail "session listing failed"

curl -fsS "$base_url/" -o "$body_file"
grep -q 'id="root"' "$body_file" || fail "web root missing SPA mount"
curl -fsS "$base_url/manifest.webmanifest" -o "$body_file"
grep -q '"short_name": "cloudfile"' "$body_file" || fail "web manifest mismatch"

curl -fsS -D "$headers_file" -o /dev/null "$base_url/"
grep -qi '^x-content-type-options: nosniff' "$headers_file" || fail "nosniff header missing"
grep -qi '^x-frame-options: DENY' "$headers_file" || fail "frame deny header missing"
expect_status 404 "$base_url/metrics"

# Create an API token from the browser session for API/WebDAV flows.
curl -fsS -b "$cookie" -H 'content-type: application/json' \
  -d '{"name":"m19-smoke","scopes":["spaces:read","spaces:write"]}' \
  "$base_url/api/v1/auth/api-tokens" -o "$tmp/token.json"
api_token="$(json_value "$tmp/token.json" token)"
[ -n "$api_token" ] || fail "API token creation failed"

curl -fsS -H "Authorization: Bearer $api_token" "$base_url/api/v1/spaces" -o "$body_file"
space_id="$(python3 - "$body_file" <<'PY'
import json
import sys

spaces = json.load(open(sys.argv[1], encoding="utf-8"))
space = next((item for item in spaces if item.get("kind") == "personal"), spaces[0])
print(space["id"])
PY
)"
[ -n "$space_id" ] || fail "personal space not found"

# Create and upload a 512 KiB file through the API proxy.
dd if=/dev/urandom of="$upload_file" bs=1024 count=512 status=none
upload_size="$(stat -c%s "$upload_file")"
upload_name="smoke-$(date +%s).bin"
curl -fsS -H "Authorization: Bearer $api_token" -H 'content-type: application/json' \
  -d "{\"name\":\"${upload_name}\",\"contentType\":\"application/octet-stream\",\"sizeBytes\":${upload_size}}" \
  "$base_url/api/v1/spaces/${space_id}/uploads" -o "$tmp/upload-session.json"
upload_id="$(json_value "$tmp/upload-session.json" id)"
[ -n "$upload_id" ] || fail "upload session creation failed"
curl -fsS -X PUT -H "Authorization: Bearer $api_token" \
  -H 'Content-Type: application/octet-stream' -H 'Expect:' \
  --data-binary "@$upload_file" \
  "$base_url/api/v1/uploads/${upload_id}/content" -o "$body_file"
curl -fsS -X POST -H "Authorization: Bearer $api_token" \
  "$base_url/api/v1/uploads/${upload_id}/complete" -o "$tmp/complete.json"
file_id="$(json_value "$tmp/complete.json" file.id)"
[ -n "$file_id" ] || fail "upload completion did not return file id"

if [ "$mode" = "source-edge" ]; then
  read -r status elapsed <<<"$(curl -sS -o "$download_file" -w '%{http_code} %{time_total}' \
    -H "Authorization: Bearer $api_token" "$base_url/api/v1/files/${file_id}/content")"
  [ "$status" = "200" ] || fail "edge-enabled file download returned $status"
  cmp -s "$upload_file" "$download_file" || fail "edge-enabled downloaded file mismatch"
  awk -v t="$elapsed" 'BEGIN { exit !(t >= 1.0) }' \
    || fail "edge download bandwidth did not slow real API response: ${elapsed}s"
  echo "edge download bandwidth observed: ${elapsed}s"
else
  curl -fsS -H "Authorization: Bearer $api_token" \
    "$base_url/api/v1/files/${file_id}/content" -o "$download_file"
  cmp -s "$upload_file" "$download_file" || fail "downloaded file content mismatch"
fi

# Public share API and /s/{token}/download edge route.
curl -fsS -H "Authorization: Bearer $api_token" -H 'content-type: application/json' \
  -d '{}' "$base_url/api/v1/nodes/file/${file_id}/share-links" -o "$tmp/share.json"
share_token="$(json_value "$tmp/share.json" token)"
[ -n "$share_token" ] || fail "public share creation failed"
curl -fsS "$base_url/api/v1/public/shares/${share_token}/content" -o "$download_file"
cmp -s "$upload_file" "$download_file" || fail "public share API content mismatch"
curl -fsS "$base_url/s/${share_token}/download" -o "$download_file"
cmp -s "$upload_file" "$download_file" || fail "public share edge download mismatch"

# WebDAV: PROPFIND, PUT, and GET through the /dav/ proxy.
propfind_body='<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:displayname/></d:prop></d:propfind>'
expect_status 207 -u "admin:${api_token}" -X PROPFIND -H 'Depth: 0' \
  -H 'Content-Type: application/xml' --data "$propfind_body" "$base_url/dav/me/"
grep -q '/dav/me/' "$body_file" || fail "WebDAV PROPFIND did not list /dav/me/"
expect_status 201 -u "admin:${api_token}" -X PUT \
  -H 'Content-Type: application/octet-stream' -H 'Expect:' \
  --data-binary "@$upload_file" "$base_url/dav/me/m19-smoke.bin"
if [ "$mode" = "source-edge" ]; then
  read -r status elapsed <<<"$(curl -sS -u "admin:${api_token}" \
    -o "$download_file" -w '%{http_code} %{time_total}' "$base_url/dav/me/m19-smoke.bin")"
  [ "$status" = "200" ] || fail "edge-enabled DAV GET returned $status"
  cmp -s "$upload_file" "$download_file" || fail "WebDAV downloaded content mismatch"
  awk -v t="$elapsed" 'BEGIN { exit !(t >= 1.0) }' \
    || fail "edge DAV bandwidth did not slow real response: ${elapsed}s"
else
  curl -fsS -u "admin:${api_token}" "$base_url/dav/me/m19-smoke.bin" -o "$download_file"
  cmp -s "$upload_file" "$download_file" || fail "WebDAV downloaded content mismatch"
fi

# SSE stays streaming through the edge.
: >"$headers_file"
: >"$body_file"
curl -sS -N --max-time 2 -D "$headers_file" -o "$body_file" \
  -H "Authorization: Bearer $api_token" "$base_url/api/v1/sync/events" 2>/dev/null || true
grep -q 'HTTP/1.1 200' "$headers_file" || fail "SSE did not return 200"
grep -qi '^content-type: text/event-stream' "$headers_file" || fail "SSE content-type mismatch"
grep -q 'retry: 3000' "$body_file" || fail "SSE did not stream initial event"

"${compose[@]}" exec -T api cloudfile db check --json >"$tmp/db-check.json" \
  || {
    cat "$tmp/db-check.json" >&2 || true
    fail "database invariant check failed"
  }
grep -q '"ok": true' "$tmp/db-check.json" \
  || {
    cat "$tmp/db-check.json" >&2 || true
    fail "database invariant check did not report ok"
  }

echo "Current-source Compose smoke passed ($mode): ${base_url}"
