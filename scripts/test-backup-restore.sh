#!/usr/bin/env bash
# CI drill: seed current-source stack, back up PostgreSQL, replace the database
# volume, restore the backup, restart the stack, and verify restored data.
set -euo pipefail

version="${CLOUDFILE_VERSION:-ci}"
image_repo="${CLOUDFILE_IMAGE_REPO:-ghcr.io/1910965005}"
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
compose_dir="$repo_root/deploy/compose"
project="cloudfile-f0-backup-$(date +%s)-$$"
http_port="${CLOUDFILE_BACKUP_DRILL_PORT:-18086}"
tmp="$(mktemp -d)"
env_file="$tmp/.env"
cookie="$tmp/cookie"
body_file="$tmp/body"
upload_file="$tmp/upload.txt"
download_file="$tmp/download.txt"
base_url="http://127.0.0.1:${http_port}"
compose=()

cleanup() {
  local status=$?
  trap - EXIT
  if [ "$status" -ne 0 ]; then
    echo "--- backup/restore drill failed ---" >&2
    if [ "${#compose[@]}" -gt 0 ]; then
      "${compose[@]}" ps >&2 || true
      "${compose[@]}" logs --no-color --tail=140 >&2 || true
    fi
  fi
  if [ "${#compose[@]}" -gt 0 ]; then
    "${compose[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
  fi
  rm -rf "$tmp"
  exit "$status"
}
trap cleanup EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

json_value() {
  python3 - "$1" "$2" <<'PY'
import json
import sys

data = json.load(open(sys.argv[1], encoding="utf-8"))
current = data
for part in sys.argv[2].split("."):
    current = current[int(part)] if isinstance(current, list) else current[part]
print(current)
PY
}

wait_ready() {
  local attempt
  for attempt in $(seq 1 120); do
    if curl -fsS "$base_url/readyz" -o "$body_file" 2>/dev/null; then
      grep -q '"status":"ready"' "$body_file" && return 0
    fi
    sleep 2
  done
  fail "stack did not become ready at $base_url/readyz"
}

wait_postgres() {
  local attempt
  for attempt in $(seq 1 90); do
    if "${compose[@]}" exec -T postgres sh -c \
      'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -tAc "SELECT 1"' >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  fail "postgres did not become ready"
}

cat >"$env_file" <<EOF
CLOUDFILE_IMAGE_REPO=${image_repo}
CLOUDFILE_VERSION=${version}
CLOUDFILE_WEB_BASE_URL=${base_url}
CLOUDFILE_COOKIE_SECURE=false
CLOUDFILE_HTTP_BIND=127.0.0.1
CLOUDFILE_HTTP_PORT=${http_port}
POSTGRES_USER=cloudfile
POSTGRES_PASSWORD=backup-db-password-0123456789
POSTGRES_DB=cloudfile
CLOUDFILE_BACKUP_DIR=${tmp}/postgres-backups
RUSTFS_ACCESS_KEY=cloudfile-backup
RUSTFS_SECRET_KEY=backup-storage-secret-0123456789
CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME=admin
CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD=backup-admin-password-0123456789
CLOUDFILE_BOOTSTRAP_TENANT_SLUG=default
CLOUDFILE_BOOTSTRAP_TENANT_NAME=Default tenant
CLOUDFILE_TOTP_ENABLED=true
CLOUDFILE_TOTP_ENCRYPTION_KEY=Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=
CLOUDFILE_TOTP_ISSUER=cloudfile
CLOUDFILE_TOTP_WINDOW=1
EOF
mkdir -p "$tmp/postgres-backups" "$tmp/backups"

cd "$compose_dir"
compose_env=(env)
while IFS= read -r env_name; do
  case "$env_name" in
    CLOUDFILE_*|DATABASE_URL|REDIS_PASSWORD|POSTGRES_*|RUSTFS_*|AWS_EC2_METADATA_DISABLED)
      compose_env+=(-u "$env_name")
      ;;
  esac
done < <(compgen -e)
compose=("${compose_env[@]}" docker compose -p "$project" \
  -f compose.yaml -f compose.http.yaml --env-file "$env_file")

echo "Starting source stack for backup drill..."
"${compose[@]}" up -d
wait_ready

echo "Seeding database and object storage..."
curl -fsS -c "$cookie" -H 'content-type: application/json' \
  -d '{"username":"admin","password":"backup-admin-password-0123456789"}' \
  "$base_url/api/v1/auth/local/login" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file" || fail "seed login failed"

curl -fsS -b "$cookie" -H 'content-type: application/json' \
  -d '{"name":"backup-drill","scopes":["spaces:read","spaces:write"]}' \
  "$base_url/api/v1/auth/api-tokens" -o "$tmp/token.json"
api_token="$(json_value "$tmp/token.json" token)"
[ -n "$api_token" ] || fail "seed API token failed"

curl -fsS -H "Authorization: Bearer $api_token" "$base_url/api/v1/spaces" -o "$body_file"
space_id="$(python3 - "$body_file" <<'PY'
import json
import sys

spaces = json.load(open(sys.argv[1], encoding="utf-8"))
space = next((item for item in spaces if item.get("kind") == "personal"), spaces[0])
print(space["id"])
PY
)"
[ -n "$space_id" ] || fail "seed personal space missing"

printf 'backup-drill-content-v1\n' >"$upload_file"
upload_size="$(stat -c%s "$upload_file")"
curl -fsS -H "Authorization: Bearer $api_token" -H 'content-type: application/json' \
  -d "{\"name\":\"backup-drill.txt\",\"contentType\":\"text/plain\",\"sizeBytes\":${upload_size}}" \
  "$base_url/api/v1/spaces/${space_id}/uploads" -o "$tmp/upload-session.json"
upload_id="$(json_value "$tmp/upload-session.json" id)"
curl -fsS -X PUT -H "Authorization: Bearer $api_token" \
  -H 'Content-Type: text/plain' -H 'Expect:' \
  --data-binary "@$upload_file" \
  "$base_url/api/v1/uploads/${upload_id}/content" -o "$body_file"
curl -fsS -X POST -H "Authorization: Bearer $api_token" \
  "$base_url/api/v1/uploads/${upload_id}/complete" -o "$tmp/complete.json"
file_id="$(json_value "$tmp/complete.json" file.id)"
[ -n "$file_id" ] || fail "seed upload completion failed"

curl -fsS -H "Authorization: Bearer $api_token" -H 'content-type: application/json' \
  -d '{}' "$base_url/api/v1/nodes/file/${file_id}/share-links" -o "$tmp/share.json"
share_token="$(json_value "$tmp/share.json" token)"
[ -n "$share_token" ] || fail "seed share link failed"

echo "Running backup script..."
CLOUDFILE_COMPOSE_PROJECT="$project" \
CLOUDFILE_COMPOSE_DIR="$compose_dir" \
CLOUDFILE_ENV_FILE="$env_file" \
CLOUDFILE_BACKUP_DIR="$tmp/backups" \
  bash "$repo_root/scripts/backup-prod.sh"
dump="$(find "$tmp/backups" -maxdepth 1 -name 'cloudfile-db-*.dump' | head -n 1)"
[ -n "$dump" ] && [ -s "$dump" ] || fail "backup dump missing"
[ -s "${dump}.sha256" ] || fail "backup checksum missing"
[ -s "${dump%.dump}.json" ] || fail "backup manifest missing"
grep -q '"migrationVersion": [1-9][0-9]*' "${dump%.dump}.json" || fail "manifest migration version missing"
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$(dirname "$dump")" && sha256sum -c "$(basename "$dump").sha256" >/dev/null)
fi

echo "Replacing PostgreSQL volume and restoring backup..."
"${compose[@]}" down
docker volume rm "${project}_postgres-data" >/dev/null
"${compose[@]}" up -d postgres
wait_postgres
CLOUDFILE_COMPOSE_PROJECT="$project" \
CLOUDFILE_COMPOSE_DIR="$compose_dir" \
CLOUDFILE_ENV_FILE="$env_file" \
  bash "$repo_root/scripts/restore-prod.sh" "$dump"

echo "Restarting full stack on restored database..."
"${compose[@]}" up -d
wait_ready

curl -fsS -c "$cookie" -H 'content-type: application/json' \
  -d '{"username":"admin","password":"backup-admin-password-0123456789"}' \
  "$base_url/api/v1/auth/local/login" -o "$body_file"
grep -q '"method":"local_admin"' "$body_file" || fail "login after restore failed"

curl -fsS -H "Authorization: Bearer $api_token" \
  "$base_url/api/v1/files/${file_id}/content" -o "$download_file"
cmp -s "$upload_file" "$download_file" || fail "restored file content mismatch"

curl -fsS "$base_url/api/v1/public/shares/${share_token}/content" -o "$download_file"
cmp -s "$upload_file" "$download_file" || fail "restored share content mismatch"

"${compose[@]}" exec -T api cloudfile db check --json >"$tmp/db-check.json" \
  || {
    cat "$tmp/db-check.json" >&2 || true
    fail "database invariant check failed after restore"
  }
grep -q '"ok": true' "$tmp/db-check.json" || fail "database invariant check not ok after restore"

echo "Backup/restore drill passed: ${dump}"
