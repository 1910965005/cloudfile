#!/usr/bin/env bash
# Post-release production Compose smoke test (single-instance HTTP or HTTPS/Caddy).
#
# Usage:
#   CLOUDFILE_VERSION=v0.4.0 scripts/smoke-prod-compose.sh http
#   CLOUDFILE_VERSION=v0.4.0 scripts/smoke-prod-compose.sh https
#
# Env:
#   CLOUDFILE_IMAGE_REPO  default ghcr.io/1910965005
#   CLOUDFILE_VERSION     required image tag, e.g. v0.4.0
#   CLOUDFILE_HTTP_PORT   default 18080 (HTTP mode only)
set -euo pipefail

mode="${1:-}"
case "$mode" in
  http|https) ;;
  *)
    echo "usage: $0 http|https" >&2
    exit 2
    ;;
esac

version="${CLOUDFILE_VERSION:?set CLOUDFILE_VERSION to the release tag}"
image_repo="${CLOUDFILE_IMAGE_REPO:-ghcr.io/1910965005}"
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
compose_dir="$repo_root/deploy/compose"
project="cloudfile-smoke-${mode}-$(date +%s)-$$"
env_file="$(mktemp)"
cookie="$(mktemp)"
body_file="$(mktemp)"
headers_file="$(mktemp)"

cleanup() {
  docker compose -p "$project" \
    -f "$compose_dir/compose.yaml" \
    ${compose_files[@]+"${compose_files[@]}"} \
    --env-file "$env_file" down -v --remove-orphans >/dev/null 2>&1 || true
  rm -f "$env_file" "$cookie" "$body_file" "$headers_file"
}

on_exit() {
  status=$?
  trap - EXIT
  if [ "$status" -ne 0 ]; then
    echo "--- compose smoke failed (mode=$mode); container status ---" >&2
    docker compose -p "$project" \
      -f "$compose_dir/compose.yaml" \
      ${compose_files[@]+"${compose_files[@]}"} \
      --env-file "$env_file" ps >&2 || true
    echo "--- recent logs ---" >&2
    docker compose -p "$project" \
      -f "$compose_dir/compose.yaml" \
      ${compose_files[@]+"${compose_files[@]}"} \
      --env-file "$env_file" logs --no-color --tail=120 >&2 || true
  fi
  cleanup
  exit "$status"
}
trap on_exit EXIT

if [ "$mode" = "http" ]; then
  http_port="${CLOUDFILE_HTTP_PORT:-18080}"
  compose_files=(-f compose.http.yaml)
  base_url="http://127.0.0.1:${http_port}"
  curl_opts=(-4 -fsS)
  domain_env=""
  web_base_url="$base_url"
  cookie_secure="false"
  http_port_env="CLOUDFILE_HTTP_PORT=${http_port}"
  http_bind_env="CLOUDFILE_HTTP_BIND=127.0.0.1"
else
  compose_files=(-f compose.caddy.yaml)
  base_url="https://localhost"
  curl_opts=(-4 -k -fsS)
  domain_env="CLOUDFILE_DOMAIN=localhost"
  web_base_url="$base_url"
  cookie_secure="true"
  http_port_env=""
  http_bind_env=""
fi

cat > "$env_file" <<EOF
CLOUDFILE_IMAGE_REPO=${image_repo}
CLOUDFILE_VERSION=${version}
CLOUDFILE_WEB_BASE_URL=${web_base_url}
CLOUDFILE_COOKIE_SECURE=${cookie_secure}
${domain_env}
${http_port_env}
${http_bind_env}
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

cd "$compose_dir"
compose=(docker compose -p "$project" -f compose.yaml "${compose_files[@]}" --env-file "$env_file")

echo "Starting Compose smoke stack ($mode) for ${image_repo}/cloudfile:${version}"
"${compose[@]}" up -d

ready=0
for _ in $(seq 1 120); do
  if curl "${curl_opts[@]}" "$base_url/readyz" -o "$body_file" 2>/dev/null; then
    ready=1
    break
  fi
  sleep 2
done
if [ "$ready" -ne 1 ]; then
  echo "stack did not become ready at $base_url/readyz within 240s" >&2
  exit 1
fi

grep -q '"status":"ready"' "$body_file"
curl "${curl_opts[@]}" "$base_url/api/v1/system/info" -o "$body_file"
grep -q '"name":"cloudfile"' "$body_file"
grep -q "\"version\":\"${version#v}\"" "$body_file"

curl "${curl_opts[@]}" "$base_url/api/v1/system/capabilities" -o "$body_file"
grep -q '"totpEnabled":true' "$body_file"
grep -q '"totpConfigured":true' "$body_file"

curl "${curl_opts[@]}" -c "$cookie" -H 'content-type: application/json' \
  -d '{"username":"admin","password":"smoke-admin-password-0123456789"}' \
  "$base_url/api/v1/auth/local/login" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file"
curl "${curl_opts[@]}" -b "$cookie" "$base_url/api/v1/auth/me" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file"
curl "${curl_opts[@]}" -b "$cookie" "$base_url/api/v1/auth/sessions" -o "$body_file"
grep -q '"current":true' "$body_file"

curl "${curl_opts[@]}" "$base_url/" -o "$body_file"
grep -q 'id="root"' "$body_file"
curl "${curl_opts[@]}" "$base_url/manifest.webmanifest" -o "$body_file"
grep -q '"short_name": "cloudfile"' "$body_file"

curl "${curl_opts[@]}" -D "$headers_file" -o /dev/null "$base_url/"
grep -qi '^x-content-type-options: nosniff' "$headers_file"
grep -qi '^x-frame-options: DENY' "$headers_file"

status="$(curl "${curl_opts[@]}" -o /dev/null -w '%{http_code}' "$base_url/metrics" 2>/dev/null || true)"
if [ "$status" != "404" ]; then
  echo "expected /metrics to return 404 through the web edge, got $status" >&2
  exit 1
fi

echo "Compose smoke passed ($mode): ${base_url}"
