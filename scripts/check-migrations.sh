#!/usr/bin/env bash
# Validate migration naming/sequence and immutable checksums of released migrations.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
migrations_dir="$repo_root/crates/cloudfile/migrations"
manifest="$repo_root/scripts/released-migrations.sha256"

fail() {
  echo "migration check failed: $*" >&2
  exit 1
}

shopt -s nullglob
files=("$migrations_dir"/[0-9][0-9][0-9][0-9]_*.sql)
[ "${#files[@]}" -gt 0 ] || fail "no migration files found in $migrations_dir"

expected=1
for file in "${files[@]}"; do
  name="$(basename "$file")"
  if [[ ! "$name" =~ ^([0-9]{4})_[a-z0-9_]+\.sql$ ]]; then
    fail "invalid migration filename: $name"
  fi
  number=$((10#${BASH_REMATCH[1]}))
  if [ "$number" -ne "$expected" ]; then
    fail "expected next migration $expected, found $name"
  fi
  expected=$((expected + 1))
done

if [ -f "$manifest" ]; then
  (cd "$migrations_dir" && sha256sum -c "$manifest" --quiet) \
    || fail "a released migration was modified or deleted"
else
  fail "released migration checksum manifest missing: $manifest"
fi

echo "migration files valid (${#files[@]} migrations)"
