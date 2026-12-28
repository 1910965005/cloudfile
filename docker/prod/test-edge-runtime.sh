#!/usr/bin/env bash
# Real Nginx container regression for M19 edge category/429/streaming behavior.
# Run on a Docker-enabled host or GitHub Actions runner. Uses only stock images.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/../.." && pwd)"
prefix="cloudfile-edge-test-$$"
network="${prefix}-net"
subnet="172.31.250.0/24"
stub_name="${prefix}-stub"
nginx_name=""
nginx_seq=0
tmp="$(mktemp -d)"

cleanup() {
  local status=$?
  trap - EXIT
  if [ "$status" -ne 0 ]; then
    echo "--- edge runtime test failed; container logs (tail) ---" >&2
    if [ -n "$nginx_name" ]; then
      docker logs "$nginx_name" >&2 2>&1 | tail -80 || true
    fi
    docker logs "$stub_name" >&2 2>&1 | tail -80 || true
  fi
  if [ -n "$nginx_name" ]; then
    docker rm -f "$nginx_name" >/dev/null 2>&1 || true
  fi
  docker rm -f "$stub_name" >/dev/null 2>&1 || true
  docker network rm "$network" >/dev/null 2>&1 || true
  rm -rf "$tmp"
  exit "$status"
}
trap cleanup EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

docker network create --driver bridge --subnet "$subnet" "$network" >/dev/null
docker run -d \
  --name "$stub_name" \
  --network "$network" \
  --network-alias api \
  --network-alias dav \
  -v "$repo_root:/src:ro" \
  python:3.12-alpine \
  python -u /src/docker/prod/edge-test-stub.py >/dev/null

base=""

start_nginx() {
  if [ -n "$nginx_name" ]; then
    docker rm -f "$nginx_name" >/dev/null 2>&1 || true
  fi
  nginx_seq=$((nginx_seq + 1))
  nginx_name="${prefix}-nginx-${nginx_seq}"
  local env_args=()
  local spec
  for spec in "$@"; do
    env_args+=(-e "$spec")
  done
  docker run -d \
    --name "$nginx_name" \
    --network "$network" \
    --network-alias web \
    -p 127.0.0.1::8080 \
    -v "$repo_root:/src:ro" \
    "${env_args[@]}" \
    nginx:1.30.9-alpine \
    sh -c 'mkdir -p /etc/nginx/edge; cp /src/docker/prod/nginx-api-proxy.inc /etc/nginx/edge/api-proxy.inc; cp /src/docker/prod/nginx.conf.template /etc/nginx/conf.d/default.conf; /src/docker/prod/edge-config.sh /etc/nginx/edge; exec nginx -g "daemon off;"' \
    >/dev/null
  local port
  port="$(docker port "$nginx_name" 8080/tcp | head -n 1 | sed 's/.*://')"
  [ -n "$port" ] || fail "could not determine published Nginx port"
  base="http://127.0.0.1:${port}"
  local attempt
  for attempt in $(seq 1 60); do
    if curl -fsS --max-time 1 "$base/healthz" >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.2
  done
  fail "Nginx did not become ready at $base"
}

# Requests helper: body -> $tmp/body, headers -> $tmp/headers, print status.
curl_status() {
  rm -f "$tmp/body" "$tmp/headers"
  curl -sS --max-time 15 -D "$tmp/headers" -o "$tmp/body" -w '%{http_code}' "$@" || true
}

assert_status() {
  local expected="$1"
  shift
  local code
  code="$(curl_status "$@")"
  if [ "$code" != "$expected" ]; then
    echo "request: curl $*" >&2
    echo "--- body ---" >&2
    cat "$tmp/body" >&2 || true
    fail "expected HTTP $expected, got $code"
  fi
}

assert_edge_429() {
  assert_status 429 "$@"
  grep -Fq '{"error":{"code":"rate_limited","message":"too many requests; retry later"}}' "$tmp/body" \
    || fail "edge 429 body did not match contract"
  grep -qi '^content-type: application/json' "$tmp/headers" || fail "edge 429 missing JSON content-type"
  grep -qi '^retry-after: 1' "$tmp/headers" || fail "edge 429 missing Retry-After: 1"
  grep -qi '^cache-control: no-store' "$tmp/headers" || fail "edge 429 missing no-store"
  grep -qi '^x-content-type-options: nosniff' "$tmp/headers" || fail "edge 429 missing nosniff"
}

assert_upstream_429() {
  assert_status 429 "$@"
  grep -Fq '{"error":{"code":"upstream_custom","message":"keep me"}}' "$tmp/body" \
    || fail "upstream 429 body was rewritten"
  grep -qi '^retry-after: 37' "$tmp/headers" || fail "upstream 429 Retry-After was rewritten"
}

measure_seconds() {
  local output
  output="$(curl -sS --max-time 15 -o "$tmp/body" -w '%{http_code} %{time_total}' "$@")" \
    || fail "timed curl failed: $*"
  printf '%s' "$output"
}

# ---------------------------------------------------------------------------
# 1. Default configuration: all limits disabled, normal traffic unaffected.
# ---------------------------------------------------------------------------
echo "Checking defaults (all limits disabled)..."
start_nginx
for _ in $(seq 1 10); do
  assert_status 200 "$base/api/v1/echo"
  assert_status 200 "$base/api/v1/auth/echo"
done

read -r code elapsed <<<"$(measure_seconds "$base/api/v1/files/id/content")"
[ "$code" = "200" ] || fail "default large download returned $code"
awk -v t="$elapsed" 'BEGIN { exit !(t < 1.5) }' || fail "default download unexpectedly slow: ${elapsed}s"

assert_status 200 "$base/s/tok/download?small=1"
grep -Fq 'small-ok' "$tmp/body" || fail "public share download body mismatch"
assert_status 200 "$base/s/tok"
assert_status 302 "$base/s/tok?download=1"
grep -Eqi '^location: (https?://[^/]+)?/s/tok/download' "$tmp/headers" \
  || fail "share ?download=1 redirect missing"
assert_status 404 "$base/metrics"
assert_status 200 "$base/healthz"
assert_status 200 "$base/readyz"
assert_status 200 "$base/"

: >"$tmp/sse-headers"
: >"$tmp/sse-body"
curl -sS -N --max-time 1.5 -D "$tmp/sse-headers" -o "$tmp/sse-body" "$base/api/v1/sync/events" 2>/dev/null || true
grep -q 'HTTP/1.1 200' "$tmp/sse-headers" || fail "default SSE did not return 200"
grep -qi '^content-type: text/event-stream' "$tmp/sse-headers" || fail "default SSE content-type mismatch"
grep -Fq 'data: hello' "$tmp/sse-body" || fail "default SSE did not stream first event"

# ---------------------------------------------------------------------------
# 2. All categories enabled with explicit trusted proxy subnet.
# ---------------------------------------------------------------------------
echo "Checking categorized limits, 429 passthrough, streaming and real IP..."
start_nginx \
  "CLOUDFILE_EDGE_TRUSTED_PROXIES=${subnet}" \
  CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=1 \
  CLOUDFILE_EDGE_API_RATE_LIMIT_BURST=1 \
  CLOUDFILE_EDGE_AUTH_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_AUTH_RATE_LIMIT_PER_SECOND=1 \
  CLOUDFILE_EDGE_AUTH_RATE_LIMIT_BURST=1 \
  CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_PER_SECOND=1 \
  CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_BURST=1 \
  CLOUDFILE_EDGE_DAV_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_RATE_LIMIT_PER_SECOND=1 \
  CLOUDFILE_EDGE_DAV_RATE_LIMIT_BURST=1 \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_KBPS=64 \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_AFTER_KB=1 \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS=64 \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_AFTER_KB=1

# Trusted proxy picks the rightmost untrusted X-Forwarded-For client.
assert_status 200 -H 'X-Forwarded-For: 203.0.113.10' "$base/api/v1/echo"
grep -Fq 'x-real-ip=203.0.113.10' "$tmp/body" || fail "trusted proxy did not use X-Forwarded-For"
assert_status 200 -H 'X-Forwarded-For: 198.51.100.77, 203.0.113.11' "$base/api/v1/echo"
grep -Fq 'x-real-ip=203.0.113.11' "$tmp/body" || fail "recursive real IP did not select rightmost untrusted hop"

# Upstream 429 is never rewritten by the edge 429 handler.
assert_upstream_429 -H 'X-Forwarded-For: 203.0.113.20' "$base/api/v1/upstream429"
assert_upstream_429 -H 'X-Forwarded-For: 203.0.113.21' "$base/api/v1/auth/upstream429"

# API category limit.
api_hit_429=0
for _ in $(seq 1 8); do
  code="$(curl_status -H 'X-Forwarded-For: 203.0.113.30' "$base/api/v1/echo")"
  if [ "$code" = "429" ]; then
    api_hit_429=1
    break
  fi
  [ "$code" = "200" ] || fail "API limit loop got unexpected HTTP $code"
done
[ "$api_hit_429" = "1" ] || fail "API rate limit never triggered"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.30' "$base/api/v1/echo"

# Exhausted API bucket for .30 must not block auth/download/system/static paths.
assert_status 200 -H 'X-Forwarded-For: 203.0.113.30' "$base/api/v1/auth/echo"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.30' "$base/api/v1/files/id/content?small=1"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.30' "$base/healthz"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.30' "$base/readyz"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.30' "$base/"

# Auth category limit is independent.
auth_hit_429=0
for _ in $(seq 1 8); do
  code="$(curl_status -H 'X-Forwarded-For: 203.0.113.31' "$base/api/v1/auth/echo")"
  if [ "$code" = "429" ]; then
    auth_hit_429=1
    break
  fi
  [ "$code" = "200" ] || fail "auth limit loop got unexpected HTTP $code"
done
[ "$auth_hit_429" = "1" ] || fail "auth rate limit never triggered"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.31' "$base/api/v1/auth/echo"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.31' "$base/api/v1/echo"

# Download/share category shares one bucket across file content and /s/.../download.
download_hit_429=0
for _ in $(seq 1 8); do
  code="$(curl_status -H 'X-Forwarded-For: 203.0.113.32' "$base/api/v1/files/id/content?small=1")"
  if [ "$code" = "429" ]; then
    download_hit_429=1
    break
  fi
  [ "$code" = "200" ] || fail "download limit loop got unexpected HTTP $code"
done
[ "$download_hit_429" = "1" ] || fail "download rate limit never triggered"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.32' "$base/s/tok/download?small=1"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.32' "$base/api/v1/echo"

# DAV category limit.
dav_hit_429=0
for _ in $(seq 1 8); do
  code="$(curl_status -H 'X-Forwarded-For: 203.0.113.33' "$base/dav/small")"
  if [ "$code" = "429" ]; then
    dav_hit_429=1
    break
  fi
  [ "$code" = "200" ] || fail "DAV limit loop got unexpected HTTP $code"
done
[ "$dav_hit_429" = "1" ] || fail "DAV rate limit never triggered"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.33' "$base/dav/small"

# Download bandwidth applies to response bytes only.
read -r code elapsed <<<"$(measure_seconds -H 'X-Forwarded-For: 203.0.113.40' "$base/api/v1/files/id/content")"
[ "$code" = "200" ] || fail "download bandwidth test returned $code"
awk -v t="$elapsed" 'BEGIN { exit !(t >= 1.5) }' \
  || fail "download bandwidth limit did not slow response: ${elapsed}s"

# Uploading a larger body is not shaped by the download bandwidth setting.
dd if=/dev/zero of="$tmp/upload.bin" bs=1024 count=256 status=none
read -r code elapsed <<<"$(measure_seconds \
  -H 'X-Forwarded-For: 203.0.113.41' \
  -H 'Content-Type: application/octet-stream' \
  --data-binary "@$tmp/upload.bin" \
  "$base/api/v1/uploads/test")"
[ "$code" = "200" ] || fail "upload test returned $code"
if ! grep -Eq '"received": *262144' "$tmp/body"; then
  echo "upload response: $(cat "$tmp/body")" >&2
  fail "upload body was not fully received"
fi
awk -v t="$elapsed" 'BEGIN { exit !(t < 1.5) }' \
  || fail "upload was unexpectedly slowed: ${elapsed}s"

# DAV response bandwidth applies, DAV upload is unaffected.
read -r code elapsed <<<"$(measure_seconds -H 'X-Forwarded-For: 203.0.113.42' "$base/dav/large")"
[ "$code" = "200" ] || fail "DAV download bandwidth test returned $code"
awk -v t="$elapsed" 'BEGIN { exit !(t >= 1.5) }' \
  || fail "DAV bandwidth limit did not slow response: ${elapsed}s"

read -r code elapsed <<<"$(measure_seconds \
  -H 'X-Forwarded-For: 203.0.113.43' \
  -X PUT \
  --data-binary "@$tmp/upload.bin" \
  "$base/dav/upload")"
[ "$code" = "201" ] || fail "DAV upload test returned $code"
awk -v t="$elapsed" 'BEGIN { exit !(t < 1.5) }' \
  || fail "DAV upload was unexpectedly slowed: ${elapsed}s"

# SSE remains an unbuffered long-lived stream despite download/DAV bandwidth limits.
: >"$tmp/sse-headers"
: >"$tmp/sse-body"
curl -sS -N --max-time 1.5 \
  -H 'X-Forwarded-For: 203.0.113.44' \
  -D "$tmp/sse-headers" -o "$tmp/sse-body" \
  "$base/api/v1/sync/events" 2>/dev/null || true
grep -q 'HTTP/1.1 200' "$tmp/sse-headers" || fail "SSE with limits enabled did not return 200"
grep -qi '^content-type: text/event-stream' "$tmp/sse-headers" || fail "SSE with limits enabled content-type mismatch"
grep -Fq 'data: hello' "$tmp/sse-body" || fail "SSE with limits enabled did not stream immediately"

assert_status 200 -H 'X-Forwarded-For: 203.0.113.45' "$base/s/tok"
assert_status 302 -H 'X-Forwarded-For: 203.0.113.45' "$base/s/tok?download=1"
assert_status 200 -H 'X-Forwarded-For: 203.0.113.46' "$base/s/tok/download?small=1"
grep -Fq 'small-ok' "$tmp/body" || fail "share download with limits enabled body mismatch"

# ---------------------------------------------------------------------------
# 3. Connection limits: second concurrent connection per IP gets 429.
# ---------------------------------------------------------------------------
echo "Checking per-IP connection limits..."
start_nginx \
  "CLOUDFILE_EDGE_TRUSTED_PROXIES=${subnet}" \
  CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_PER_IP=1 \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_KBPS=64 \
  CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_AFTER_KB=1 \
  CLOUDFILE_EDGE_DAV_CONN_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_CONN_LIMIT_PER_IP=1 \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS=64 \
  CLOUDFILE_EDGE_DAV_BANDWIDTH_AFTER_KB=1

curl -sS --max-time 15 \
  -H 'X-Forwarded-For: 203.0.113.50' \
  -o /dev/null -w '%{http_code}' \
  "$base/api/v1/files/id/content" >"$tmp/first-download" &
pid=$!
sleep 0.3
kill -0 "$pid" 2>/dev/null || fail "first download finished before concurrency check"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.50' "$base/api/v1/files/id/content"
wait "$pid"
[ "$(cat "$tmp/first-download")" = "200" ] || fail "first download did not finish with 200"

curl -sS --max-time 15 \
  -H 'X-Forwarded-For: 203.0.113.51' \
  -o /dev/null -w '%{http_code}' \
  "$base/dav/large" >"$tmp/first-dav" &
pid=$!
sleep 0.3
kill -0 "$pid" 2>/dev/null || fail "first DAV download finished before concurrency check"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.51' "$base/dav/large"
wait "$pid"
[ "$(cat "$tmp/first-dav")" = "200" ] || fail "first DAV download did not finish with 200"

# ---------------------------------------------------------------------------
# 4. Untrusted default: X-Forwarded-For is ignored and cannot create buckets.
# ---------------------------------------------------------------------------
echo "Checking untrusted forwarded headers..."
start_nginx \
  CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED=true \
  CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND=1 \
  CLOUDFILE_EDGE_API_RATE_LIMIT_BURST=1

assert_status 200 -H 'X-Forwarded-For: 203.0.113.100' "$base/api/v1/echo"
if grep -Fq 'x-real-ip=203.0.113.100' "$tmp/body"; then
  fail "untrusted X-Forwarded-For was used as the real client IP"
fi

spoof_hit_429=0
for i in $(seq 1 8); do
  code="$(curl_status -H "X-Forwarded-For: 203.0.113.$((100 + i))" "$base/api/v1/echo")"
  if [ "$code" = "429" ]; then
    spoof_hit_429=1
    break
  fi
  [ "$code" = "200" ] || fail "untrusted spoof loop got unexpected HTTP $code"
done
[ "$spoof_hit_429" = "1" ] || fail "changing spoofed X-Forwarded-For bypassed the untrusted limit"
assert_edge_429 -H 'X-Forwarded-For: 203.0.113.200' "$base/api/v1/echo"

echo "edge runtime tests passed"
