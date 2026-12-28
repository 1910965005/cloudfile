#!/usr/bin/env bash
# Create a PostgreSQL custom-format backup for the running production Compose stack.
#
# Env:
#   CLOUDFILE_COMPOSE_PROJECT  Compose project name (default: cloudfile-prod)
#   CLOUDFILE_COMPOSE_DIR      Directory containing compose.yaml (default: deploy/compose)
#   CLOUDFILE_ENV_FILE         Env file used by the stack (default: <compose dir>/.env)
#   CLOUDFILE_BACKUP_DIR       Output directory (default: <compose dir>/backups)
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
compose_dir="${CLOUDFILE_COMPOSE_DIR:-$repo_root/deploy/compose}"
env_file="${CLOUDFILE_ENV_FILE:-$compose_dir/.env}"
project="${CLOUDFILE_COMPOSE_PROJECT:-cloudfile-prod}"
backup_dir="${CLOUDFILE_BACKUP_DIR:-$compose_dir/backups}"

fail() {
  echo "backup failed: $*" >&2
  exit 1
}

hash_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    fail "neither sha256sum nor shasum is available"
  fi
}

[ -f "$env_file" ] || fail "env file not found: $env_file"
[ -d "$compose_dir" ] || fail "compose directory not found: $compose_dir"
umask 077
mkdir -p "$backup_dir"

cd "$compose_dir"
compose=(docker compose -p "$project" -f compose.yaml --env-file "$env_file")
if ! "${compose[@]}" exec -T postgres true >/dev/null 2>&1; then
  fail "postgres service is not running for Compose project '$project'; external DB deployments must use provider-native backup tools"
fi

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
base="cloudfile-db-${stamp}"
dump="$backup_dir/${base}.dump"
tmp_dump="$backup_dir/.${base}.dump.tmp"
manifest="$backup_dir/${base}.json"
cleanup_tmp() {
  rm -f "$tmp_dump"
}
trap cleanup_tmp EXIT

echo "Creating PostgreSQL backup for project '$project'..."
"${compose[@]}" exec -T postgres sh -c \
  'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --format=custom --no-owner --no-privileges' \
  >"$tmp_dump"
[ -s "$tmp_dump" ] || fail "pg_dump produced an empty file"
mv "$tmp_dump" "$dump"
trap - EXIT

dump_hash="$(hash_file "$dump")"
checksum="$dump.sha256"
printf '%s  %s\n' "$dump_hash" "$(basename "$dump")" >"$checksum"

if ! migration_version="$("${compose[@]}" exec -T postgres sh -c \
  'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -tAc "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success" 2>/dev/null' \
  | tr -d '[:space:]')"; then
  migration_version=0
fi
case "$migration_version" in
  ''|*[!0-9]*) migration_version=0 ;;
esac

cloudfile_version="$(grep -E '^CLOUDFILE_VERSION=' "$env_file" | tail -n 1 | cut -d= -f2- || true)"
cloudfile_version="${cloudfile_version:-unknown}"
cloudfile_version="${cloudfile_version//[^A-Za-z0-9._-]/_}"
created_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

cat >"$manifest" <<EOF
{
  "format": "pg_dump_custom",
  "dump": "$(basename "$dump")",
  "sha256": "${dump_hash}",
  "migrationVersion": ${migration_version},
  "cloudfileVersion": "${cloudfile_version}",
  "createdAt": "${created_at}"
}
EOF

chmod 600 "$dump" "$checksum" "$manifest"
echo "backup created: $dump"
echo "sha256: $dump_hash"
echo "manifest: $manifest"
