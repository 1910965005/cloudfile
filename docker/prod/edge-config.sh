#!/bin/sh
# Generate optional Nginx edge rate/connection/bandwidth include files from env.
# All limits default to disabled; only positive integers are accepted.
set -eu

dir=/etc/nginx/edge
mkdir -p "$dir"

is_enabled() {
  case "$(printf '%s' "${1:-false}" | tr '[:upper:]' '[:lower:]')" in
    1|true|yes|on) return 0 ;;
    *) return 1 ;;
  esac
}

number_or() {
  name="$1"; fallback="$2"
  raw="$(eval "printf '%s' \"\${$name:-\"$fallback\"}\"")"
  case "$raw" in
    ''|*[!0-9]*) echo "invalid $name: expected a non-negative integer" >&2; exit 1 ;;
  esac
  if [ "$raw" -le 0 ]; then
    echo "invalid $name: must be greater than zero" >&2; exit 1
  fi
  printf '%s' "$raw"
}

: > "$dir/http.inc"
: > "$dir/server.inc"
: > "$dir/bandwidth.inc"

# Trust forwarded IPs only from loopback/private proxy networks (Caddy / Docker).
cat > "$dir/server.inc" <<'INC'
set_real_ip_from 127.0.0.1;
set_real_ip_from 10.0.0.0/8;
set_real_ip_from 172.16.0.0/12;
set_real_ip_from 192.168.0.0/16;
real_ip_header X-Forwarded-For;
real_ip_recursive on;
INC

if is_enabled "${CLOUDFILE_EDGE_RATE_LIMIT_ENABLED:-false}"; then
  rps="$(number_or CLOUDFILE_EDGE_RATE_LIMIT_PER_SECOND 20)"
  burst="$(number_or CLOUDFILE_EDGE_RATE_LIMIT_BURST 40)"
  printf 'limit_req_zone $binary_remote_addr zone=edge_req:10m rate=%sr/s;\n' "$rps" >> "$dir/http.inc"
  printf 'limit_req zone=edge_req burst=%s nodelay;\nlimit_req_status 429;\n' "$burst" >> "$dir/server.inc"
fi

if is_enabled "${CLOUDFILE_EDGE_CONN_LIMIT_ENABLED:-false}"; then
  max_conn="$(number_or CLOUDFILE_EDGE_CONN_LIMIT_PER_IP 16)"
  printf 'limit_conn_zone $binary_remote_addr zone=edge_conn:10m;\n' >> "$dir/http.inc"
  printf 'limit_conn edge_conn %s;\nlimit_conn_status 429;\n' "$max_conn" >> "$dir/server.inc"
fi

if is_enabled "${CLOUDFILE_EDGE_BANDWIDTH_LIMIT_ENABLED:-false}"; then
  kbps="$(number_or CLOUDFILE_EDGE_BANDWIDTH_KBPS 4096)"
  after="$(number_or CLOUDFILE_EDGE_BANDWIDTH_AFTER_KB 1024)"
  printf 'limit_rate %sk;\nlimit_rate_after %sk;\n' "$kbps" "$after" >> "$dir/bandwidth.inc"
fi

echo "edge limits: rate=${CLOUDFILE_EDGE_RATE_LIMIT_ENABLED:-false} conn=${CLOUDFILE_EDGE_CONN_LIMIT_ENABLED:-false} bandwidth=${CLOUDFILE_EDGE_BANDWIDTH_LIMIT_ENABLED:-false}"
