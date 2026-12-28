#!/usr/bin/env bash
# Restore a PostgreSQL custom-format backup into the running production Compose stack.
#
# Usage:
#   scripts/restore-prod.sh <dump-file> [--force]
#
# Env:
#   CLOUDFILE_COMPOSE_PROJECT  Compose project name (default: cloudfile-prod)
#   CLOUDFILE_COMPOSE_DIR      Directory containing compose.yaml (default: deploy/compose)
#   CLOUDFILE_ENV_FILE         Env file used by the stack (default: <compose dir>/.env)
set -euo pipefail

usage() {
  echo "usage: $0 <cloudfile-db-*.dump> [--force]" >&2
  exit 2
}

dump=""
force=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --force) force=1 ;;
    -h|--help) sed -n '1,10p' "$0"; exit 0 ;;
    -*) echo "unknown option: $1" >&2; usage ;;
    *)
      [ -z "$dump" ] || usage
      dump="$1"
      ;;
  esac
  shift
done
[ -n "$dump" ] || usage
[ -f "$dump" ] || { echo "restore failed: dump not found: $dump" >&2; exit 1; }

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
compose_dir="${CLOUDFILE_COMPOSE_DIR:-$repo_root/deploy/compose}"
env_file="${CLOUDFILE_ENV_FILE:-$compose_dir/.env}"
project="${CLOUDFILE_COMPOSE_PROJECT:-cloudfile-prod}"

fail() {
  echo "restore failed: $*" >&2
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

checksum="${dump}.sha256"
[ -f "$checksum" ] || fail "checksum file not found: $checksum"
expected_hash="$(awk 'NR == 1 {print $1}' "$checksum")"
[ -n "$expected_hash" ] || fail "checksum file is empty: $checksum"
actual_hash="$(hash_file "$dump")"
[ "$expected_hash" = "$actual_hash" ] || fail "checksum mismatch for $dump"

[ -f "$env_file" ] || fail "env file not found: $env_file"
[ -d "$compose_dir" ] || fail "compose directory not found: $compose_dir"

cd "$compose_dir"
compose=(docker compose -p "$project" -f compose.yaml --env-file "$env_file")
if ! "${compose[@]}" exec -T postgres true >/dev/null 2>&1; then
  fail "postgres service is not running for Compose project '$project'; restore to a fresh local postgres container or use provider-native restore tools"
fi

table_count="$("${compose[@]}" exec -T postgres sh -c \
  'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -tAc "SELECT count(*) FROM information_schema.tables WHERE table_schema = current_schema()"' \
  | tr -d '[:space:]')"
case "$table_count" in
  ''|*[!0-9]*) fail "could not inspect target database" ;;
esac
if [ "$table_count" -gt 0 ]; then
  if [ "$force" -ne 1 ]; then
    fail "target database is not empty ($table_count tables); restore into a fresh database or rerun with --force"
  fi
  echo "Dropping and recreating public schema in project '$project' (--force)..."
  "${compose[@]}" exec -T postgres sh -c \
    'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -v ON_ERROR_STOP=1 -c "DROP SCHEMA public CASCADE; CREATE SCHEMA public;"' \
    >/dev/null
fi

manifest="${dump%.dump}.json"
if [ -f "$manifest" ]; then
  echo "Restoring backup manifest: $manifest"
fi

echo "Restoring $dump into project '$project'..."
"${compose[@]}" exec -T postgres sh -c \
  'pg_restore --no-owner --no-privileges -U "$POSTGRES_USER" -d "$POSTGRES_DB"' \
  <"$dump"
echo "restore complete"
echo "Next: start/restart API so pending migrations run, then run: cloudfile db check"
