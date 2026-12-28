#!/usr/bin/env python3
"""Tiny dual-port upstream stub for Nginx edge limit runtime tests.

Listens on 8080 (API) and 8081 (DAV) and implements only the endpoint shapes
needed by test-edge-runtime.sh. It deliberately does not depend on the Rust
application so edge behavior can be tested in isolation.
"""

from __future__ import annotations

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.parse import parse_qs, urlparse

LARGE_SIZE = 256 * 1024
SSE_HOLD_SECONDS = 2.5


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, _format: str, *_args: object) -> None:
        return

    def _send(
        self,
        status: int,
        body: bytes = b"",
        content_type: str = "text/plain; charset=utf-8",
        headers: dict[str, str] | None = None,
    ) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        if self.command != "HEAD" and body:
            self.wfile.write(body)

    def _large(self) -> None:
        self._send(200, b"d" * LARGE_SIZE, "application/octet-stream")

    def _sse(self) -> None:
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            self.wfile.write(b"data: hello\n\n")
            self.wfile.flush()
            time.sleep(SSE_HOLD_SECONDS)
            self.wfile.write(b"data: bye\n\n")
            self.wfile.flush()
        except BrokenPipeError:
            pass
        self.close_connection = True

    def _read_body(self) -> int:
        transfer_encoding = self.headers.get("Transfer-Encoding", "").lower()
        if "chunked" in transfer_encoding:
            total = 0
            while True:
                line = self.rfile.readline().strip()
                if not line:
                    continue
                size = int(line.split(b";", 1)[0], 16)
                if size == 0:
                    while True:
                        trailer = self.rfile.readline()
                        if trailer in (b"\r\n", b"\n", b""):
                            break
                    break
                remaining = size
                while remaining > 0:
                    chunk = self.rfile.read(min(65536, remaining))
                    if not chunk:
                        return total
                    remaining -= len(chunk)
                    total += len(chunk)
                self.rfile.read(2)
            return total

        raw_length = self.headers.get("Content-Length", "0") or "0"
        try:
            remaining = int(raw_length)
        except ValueError:
            remaining = 0
        total = 0
        while remaining > 0:
            chunk = self.rfile.read(min(65536, remaining))
            if not chunk:
                break
            remaining -= len(chunk)
            total += len(chunk)
        return total

    def _is_dav(self) -> bool:
        return self.server.server_port == 8081

    def do_HEAD(self) -> None:
        self.do_GET()

    def do_GET(self) -> None:
        parsed = urlparse(self.path)
        path = parsed.path
        query = parse_qs(parsed.query)

        if path == "/api/v1/sync/events":
            self._sse()
            return
        if path in ("/healthz", "/readyz"):
            self._send(200, b'{"status":"ready"}', "application/json")
            return
        if path.endswith("/upstream429"):
            self._send(
                429,
                b'{"error":{"code":"upstream_custom","message":"keep me"}}',
                "application/json",
                {"Retry-After": "37"},
            )
            return
        if path == "/api/v1/echo" or path.endswith("/echo"):
            real_ip = self.headers.get("X-Real-IP", "")
            self._send(200, f"x-real-ip={real_ip}\n".encode())
            return

        if self._is_dav():
            if path == "/dav/large":
                self._large()
            else:
                self._send(200, b"dav-ok")
            return

        if path.startswith("/api/v1/files/") and (
            path.endswith("/content") or path.endswith("/download")
        ):
            if query.get("small"):
                self._send(200, b"small-ok")
            else:
                self._large()
            return
        if path.startswith("/api/v1/public/shares/") and path.endswith("/download"):
            if query.get("small"):
                self._send(200, b"small-ok")
            else:
                self._large()
            return

        self._send(200, f"ok:{path}\n".encode())

    def do_POST(self) -> None:
        self._handle_body()

    def do_PUT(self) -> None:
        self._handle_body()

    def _handle_body(self) -> None:
        received = self._read_body()
        parsed = urlparse(self.path)
        if self._is_dav() and parsed.path.startswith("/dav/"):
            self._send(201, b"")
            return
        body = json.dumps({"received": received}).encode()
        self._send(200, body, "application/json")


def serve(port: int) -> None:
    server = ThreadingHTTPServer(("0.0.0.0", port), Handler)
    server.serve_forever()


def main() -> int:
    threads = [Thread(target=serve, args=(port,), daemon=True) for port in (8080, 8081)]
    for thread in threads:
        thread.start()
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        return 0


if __name__ == "__main__":
    sys.exit(main())
