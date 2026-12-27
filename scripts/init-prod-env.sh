#!/usr/bin/env bash
# Generate a production deploy/compose/.env with strong random secrets.
#
# Usage:
#   scripts/init-prod-env.sh [--domain drive.example.com] [--version v0.1.0]
#                            [--output deploy/compose/.env] [--force]
#
# The generated file has permissions 0600. The template deploy/compose/.env.example
# is never modified; root .env.example (development) is kept separately.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
out="$repo_root/deploy/compose/.env"
template="$repo_root/deploy/compose/.env.example"
domain=""
version=""
force=0

while [ $# -gt 0 ]; do
  case "$1" in
    --domain)
      domain="${2:?--domain requires a value}"
      shift 2
      ;;
    --version)
      version="${2:?--version requires a value}"
      shift 2
      ;;
    --output)
      out="${2:?--output requires a value}"
      shift 2
      ;;
    --force)
      force=1
      shift
      ;;
    -h|--help)
      sed -n '1,12p' "$0"
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [ ! -f "$template" ]; then
  echo "template not found: $template" >&2
  exit 1
fi
if [ -e "$out" ] && [ "$force" -ne 1 ]; then
  echo "refusing to overwrite existing $out (pass --force to replace)" >&2
  exit 1
fi

random_hex() {
  local bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "$bytes"
  else
    od -An -N "$bytes" -tx1 /dev/urandom | tr -d ' \n'
  fi
}

random_base64() {
  local bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -base64 "$bytes" | tr -d '\n'
  else
    head -c "$bytes" /dev/urandom | base64 | tr -d '\n'
  fi
}

db_password="$(random_hex 24)"
rustfs_key="cloudfile-$(random_hex 8)"
rustfs_secret="$(random_hex 32)"
admin_password="$(random_hex 20)"
redis_password="$(random_hex 24)"
totp_key="$(random_base64 32)"

mkdir -p "$(dirname "$out")"
cp "$template" "$out"

replace_var() {
  local key="$1" value="$2"
  # Avoid sed delimiter issues by using '|' and escaping '|'/'&' in value.
  local escaped
  escaped="$(printf '%s' "$value" | sed -e 's/[&|]/\\&/g')"
  sed -i.bak "s|^${key}=.*|${key}=${escaped}|" "$out"
}

replace_var POSTGRES_PASSWORD "$db_password"
replace_var RUSTFS_ACCESS_KEY "$rustfs_key"
replace_var RUSTFS_SECRET_KEY "$rustfs_secret"
replace_var CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD "$admin_password"
replace_var REDIS_PASSWORD "$redis_password"
replace_var CLOUDFILE_TOTP_ENCRYPTION_KEY "$totp_key"
if [ -n "$version" ]; then
  replace_var CLOUDFILE_VERSION "$version"
fi
if [ -n "$domain" ]; then
  replace_var CLOUDFILE_WEB_BASE_URL "https://${domain}"
  replace_var CLOUDFILE_COOKIE_SECURE "true"
  if grep -q '^CLOUDFILE_DOMAIN=' "$out"; then
    replace_var CLOUDFILE_DOMAIN "$domain"
  else
    printf '\nCLOUDFILE_DOMAIN=%s\n' "$domain" >> "$out"
  fi
  # Keep the Caddyfile mount relative path; compose.caddy.yaml requires the domain.
fi
rm -f "${out}.bak"
chmod 600 "$out"
mkdir -p "$repo_root/deploy/compose/backups"
chmod 700 "$repo_root/deploy/compose/backups"

echo "created $out (mode 0600)"
echo "bootstrap admin: $(grep '^CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME=' "$out" | cut -d= -f2-) / $admin_password"
echo "database password and RustFS secrets were generated randomly; they are stored only in $out"
echo
if [ -n "$domain" ]; then
  echo "Next (HTTPS via Caddy):"
  echo "  cd \"$repo_root/deploy/compose\""
  echo "  docker compose -f compose.yaml -f compose.caddy.yaml --env-file .env up -d"
else
  echo "Next (HTTP default, port 80):"
  echo "  cd \"$repo_root/deploy/compose\""
  echo "  docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d"
fi
