#!/bin/sh
# Runs inside nginx:1.30.9-alpine with the repository mounted at /src.
set -eu

out=/etc/nginx/edge
generator=/src/docker/prod/edge-config.sh

reset_config() {
  rm -rf "$out"
  mkdir -p "$out"
  cp /src/docker/prod/nginx-api-proxy.inc "$out/api-proxy.inc"
}

run_ok() {
  reset_config
  env -i PATH="$PATH" "$@" "$generator" "$out" >/dev/null
  nginx -t >/dev/null 2>&1
}

expect_fail() {
  reset_config
  if env -i PATH="$PATH" "$@" "$generator" "$out" >/dev/null 2>&1; then
    echo "expected edge configuration failure: $*" >&2
    exit 1
  fi
}

cp /src/docker/prod/nginx.conf.template /etc/nginx/conf.d/default.conf

# Defaults: every generated include is empty and Nginx accepts the config.
run_ok
for file in \
  http.inc realip.inc api.inc auth.inc download.inc dav.inc \
  bandwidth-download.inc bandwidth-dav.inc
do
  if [ -s "$out/$file" ]; then
    echo "default edge config left $file non-empty" >&2
    exit 1
  fi
done

# Invalid booleans, zero/negative/non-numeric values and malformed proxies fail.
expect_fail CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=maybe
expect_fail CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=0
expect_fail CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=abc
expect_fail CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true CLOUDFILE_EDGE_API_RATE_LIMIT_BURST=-1
expect_fail CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_ENABLED=true CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_PER_IP=0
expect_fail CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=maybe
expect_fail CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=true CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS=0
expect_fail CLOUDFILE_EDGE_TRUSTED_PROXIES=10.0.0.0/33
expect_fail CLOUDFILE_EDGE_TRUSTED_PROXIES=10.0.0.256
expect_fail 'CLOUDFILE_EDGE_TRUSTED_PROXIES=10.0.0.1;return 200'
expect_fail CLOUDFILE_EDGE_TRUSTED_PROXIES=10.0.0.1,,10.0.0.2

# Single category: only API zones/directives exist.
run_ok \
  CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=3 \
  CLOUDFILE_EDGE_API_RATE_LIMIT_BURST=5
grep -q 'limit_req_zone \$binary_remote_addr zone=edge_api_req:10m rate=3r/s;' "$out/http.inc"
grep -q 'limit_req zone=edge_api_req burst=5 nodelay;' "$out/api.inc"
grep -q 'error_page 429 = @edge_rate_limited;' "$out/api.inc"
for file in auth.inc download.inc dav.inc bandwidth-download.inc bandwidth-dav.inc realip.inc; do
  if [ -s "$out/$file" ]; then
    echo "API-only config unexpectedly populated $file" >&2
    exit 1
  fi
done

# All categories plus multiple trusted proxies validate and stay isolated.
run_ok \
  'CLOUDFILE_EDGE_TRUSTED_PROXIES=127.0.0.1, 172.30.0.0/24' \
  CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_AUTH_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_CONN_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=true
grep -q 'set_real_ip_from 127.0.0.1;' "$out/realip.inc"
grep -q 'set_real_ip_from 172.30.0.0/24;' "$out/realip.inc"
grep -q 'real_ip_header X-Forwarded-For;' "$out/realip.inc"
grep -q 'real_ip_recursive on;' "$out/realip.inc"
for zone in edge_api_req edge_auth_req edge_download_req edge_download_conn edge_dav_req edge_dav_conn; do
  grep -q "zone=$zone:" "$out/http.inc"
done
for file in api.inc auth.inc download.inc dav.inc; do
  grep -q 'error_page 429 = @edge_rate_limited;' "$out/$file"
  if [ "$(grep -c '^error_page 429' "$out/$file")" -ne 1 ]; then
    echo "$file has duplicate 429 error_page directives" >&2
    exit 1
  fi
done
grep -q 'limit_req zone=edge_download_req' "$out/download.inc"
grep -q 'limit_conn edge_download_conn 8;' "$out/download.inc"
grep -q 'limit_rate 4096k;' "$out/bandwidth-download.inc"
grep -q 'limit_rate_after 1024k;' "$out/bandwidth-download.inc"
grep -q 'limit_req zone=edge_dav_req' "$out/dav.inc"
grep -q 'limit_conn edge_dav_conn 16;' "$out/dav.inc"
grep -q 'limit_rate 4096k;' "$out/bandwidth-dav.inc"

# Re-running with limits disabled must clear previous generated files.
run_ok
if [ -s "$out/http.inc" ] || [ -s "$out/api.inc" ] || [ -s "$out/realip.inc" ]; then
  echo "re-generated default config did not clear previous includes" >&2
  exit 1
fi

echo "edge config tests passed"
