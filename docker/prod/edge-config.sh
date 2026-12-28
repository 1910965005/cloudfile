#!/bin/sh
# Generate optional Nginx edge real-IP and categorized rate/connection/bandwidth
# include files from environment variables.
#
# Usage: edge-config.sh [output-dir]
# All limits default to disabled. Invalid values fail before Nginx starts.
set -eu

dir="${1:-/etc/nginx/edge}"
mkdir -p "$dir"

fail() {
  echo "invalid edge config: $*" >&2
  exit 1
}

env_value() {
  name="$1"
  eval "raw=\${$name-}"
  printf '%s' "$raw"
}

bool_value() {
  name="$1"
  raw="$(env_value "$name")"
  normalized="$(printf '%s' "$raw" | tr '[:upper:]' '[:lower:]')"
  case "$normalized" in
    ''|0|false|no|off) printf 'false' ;;
    1|true|yes|on) printf 'true' ;;
    *) fail "$name must be a boolean (true/false)" ;;
  esac
}

number_or() {
  name="$1"
  fallback="$2"
  raw="$(env_value "$name")"
  if [ -z "$raw" ]; then
    raw="$fallback"
  fi
  case "$raw" in
    ''|*[!0-9]*) fail "$name must be a positive integer" ;;
  esac
  if ! [ "$raw" -gt 0 ] 2>/dev/null; then
    fail "$name must be greater than zero"
  fi
  printf '%s' "$raw"
}

trim_ws() {
  printf '%s' "$1" | tr -d '[:space:]'
}

is_ipv4_cidr() {
  printf '%s\n' "$1" | awk -F/ '
    NF > 2 { exit 1 }
    NF == 2 {
      if ($2 !~ /^[0-9]+$/ || $2 + 0 < 0 || $2 + 0 > 32) exit 1
    }
    {
      n = split($1, octets, ".")
      if (n != 4) exit 1
      for (i = 1; i <= 4; i++) {
        if (octets[i] !~ /^[0-9]+$/ || length(octets[i]) > 3) exit 1
        if (octets[i] + 0 < 0 || octets[i] + 0 > 255) exit 1
      }
    }
  '
}

for file in \
  http.inc realip.inc api.inc auth.inc download.inc dav.inc \
  bandwidth-download.inc bandwidth-dav.inc
do
  : > "$dir/$file"
done

# Trust forwarded client addresses only from explicitly configured IPv4
# addresses/CIDRs. Empty means no forwarding headers are trusted.
proxies="$(trim_ws "$(env_value CLOUDFILE_EDGE_TRUSTED_PROXIES)")"
if [ -n "$proxies" ]; then
  case "$proxies" in
    ,*|*,|*,,*) fail "CLOUDFILE_EDGE_TRUSTED_PROXIES contains an empty entry" ;;
  esac
  old_ifs=$IFS
  IFS=,
  set -f
  for entry in $proxies; do
    if ! is_ipv4_cidr "$entry"; then
      IFS=$old_ifs
      set +f
      fail "CLOUDFILE_EDGE_TRUSTED_PROXIES has invalid IPv4 address/CIDR: $entry"
    fi
    printf 'set_real_ip_from %s;\n' "$entry" >> "$dir/realip.inc"
  done
  IFS=$old_ifs
  set +f
  printf 'real_ip_header X-Forwarded-For;\nreal_ip_recursive on;\n' >> "$dir/realip.inc"
fi

enable_rate() {
  base="$1"
  zone="$2"
  target="$3"
  fallback_rps="$4"
  fallback_burst="$5"
  enabled="$(bool_value "${base}_ENABLED")" || exit 1
  if [ "$enabled" != "true" ]; then
    return 0
  fi
  rps="$(number_or "${base}_PER_SECOND" "$fallback_rps")" || exit 1
  burst="$(number_or "${base}_BURST" "$fallback_burst")" || exit 1
  printf 'limit_req_zone $binary_remote_addr zone=%s:10m rate=%sr/s;\n' \
    "$zone" "$rps" >> "$dir/http.inc"
  {
    printf 'limit_req zone=%s burst=%s nodelay;\n' "$zone" "$burst"
    printf 'limit_req_status 429;\n'
  } >> "$dir/$target"
}

enable_conn() {
  base="$1"
  zone="$2"
  target="$3"
  fallback_per_ip="$4"
  enabled="$(bool_value "${base}_ENABLED")" || exit 1
  if [ "$enabled" != "true" ]; then
    return 0
  fi
  per_ip="$(number_or "${base}_PER_IP" "$fallback_per_ip")" || exit 1
  printf 'limit_conn_zone $binary_remote_addr zone=%s:10m;\n' \
    "$zone" >> "$dir/http.inc"
  {
    printf 'limit_conn %s %s;\n' "$zone" "$per_ip"
    printf 'limit_conn_status 429;\n'
  } >> "$dir/$target"
}

enable_bandwidth() {
  prefix="$1"
  target="$2"
  enabled="$(bool_value "${prefix}_LIMIT_ENABLED")" || exit 1
  if [ "$enabled" != "true" ]; then
    return 0
  fi
  kbps="$(number_or "${prefix}_KBPS" 4096)" || exit 1
  after="$(number_or "${prefix}_AFTER_KB" 1024)" || exit 1
  {
    printf 'limit_rate %sk;\n' "$kbps"
    printf 'limit_rate_after %sk;\n' "$after"
  } >> "$dir/$target"
}

enable_rate CLOUDFILE_EDGE_API_RATE_LIMIT edge_api_req api.inc 20 40
enable_rate CLOUDFILE_EDGE_AUTH_RATE_LIMIT edge_auth_req auth.inc 5 10
enable_rate CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT edge_download_req download.inc 20 40
enable_rate CLOUDFILE_EDGE_DAV_RATE_LIMIT edge_dav_req dav.inc 20 40

enable_conn CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT edge_download_conn download.inc 8
enable_conn CLOUDFILE_EDGE_DAV_CONN_LIMIT edge_dav_conn dav.inc 16

enable_bandwidth CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH bandwidth-download.inc
enable_bandwidth CLOUDFILE_EDGE_DAV_BANDWIDTH bandwidth-dav.inc

# Edge-generated 429 responses use the shared JSON handler. proxy_intercept_errors
# stays off so upstream API 429 responses and their Retry-After pass through.
for target in api.inc auth.inc download.inc dav.inc; do
  if [ -s "$dir/$target" ]; then
    printf 'error_page 429 = @edge_rate_limited;\n' >> "$dir/$target"
  fi
done

echo "edge configuration generated in $dir"
