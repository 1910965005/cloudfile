#!/usr/bin/env bash
# Enforce the v0.10 client-kernel dependency boundaries.
#
# Kernel crates may only depend on the public REST API boundary and lower
# kernel layers. They must not depend on server crates, CLI UI crates,
# database/HTTP-server drivers, or create reverse/cyclic dependencies.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"

python3 - <<'PY'
import json
import subprocess
import sys

kernel = [
    "cloudfile-sdk",
    "cloudfile-transfer",
    "cloudfile-store",
    "cloudfile-sync",
    "cloudfile-client",
]
shell = ["cloudfile-cli"]
server = ["cloudfile", "cloudfile-storage", "cloudfile-preview", "cloudfile-dav"]

forbidden_normal = set(
    server
    + shell
    + [
        "clap",
        "reedline",
        "nu-ansi-term",
        "axum",
        "sqlx",
        "rusqlite",
        "libsqlite3-sys",
    ]
)
allowed_kernel_edges = {
    "cloudfile-sdk": set(),
    "cloudfile-store": set(),
    "cloudfile-transfer": {"cloudfile-sdk", "cloudfile-store"},
    "cloudfile-sync": {"cloudfile-sdk", "cloudfile-store", "cloudfile-transfer"},
    "cloudfile-client": {
        "cloudfile-sdk",
        "cloudfile-store",
        "cloudfile-sync",
        "cloudfile-transfer",
    },
}


def fail(message: str) -> None:
    print(f"kernel boundary check failed: {message}", file=sys.stderr)
    raise SystemExit(1)


metadata = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        text=True,
    )
)
packages = {package["name"]: package for package in metadata["packages"]}

for required in kernel + shell + server:
    if required not in packages:
        fail(f"workspace package missing: {required}")

for package_name in kernel:
    package = packages[package_name]
    for dependency in package.get("dependencies", []):
        name = dependency["name"]
        kind = dependency.get("kind") or "normal"
        if name in server:
            fail(f"{package_name} ({kind}) must not depend on server crate {name}")
        if kind != "normal":
            continue
        if name in forbidden_normal:
            fail(f"{package_name} normal dependency is forbidden: {name}")
        if name in kernel and name not in allowed_kernel_edges[package_name]:
            fail(
                f"{package_name} must not depend on kernel crate {name}"
                f" (allowed: {sorted(allowed_kernel_edges[package_name])})"
            )

for dependency in packages["cloudfile-cli"].get("dependencies", []):
    kind = dependency.get("kind") or "normal"
    if kind != "normal":
        continue
    name = dependency["name"]
    if name in kernel and name != "cloudfile-client":
        fail(f"cloudfile-cli must depend on cloudfile-client only, found {name}")

for package_name in server:
    for dependency in packages[package_name].get("dependencies", []):
        kind = dependency.get("kind") or "normal"
        if kind == "normal" and dependency["name"] in kernel:
            fail(
                f"server crate {package_name} must not depend on kernel crate"
                f" {dependency['name']}"
            )

# Check transitive normal dependencies of each kernel crate against the
# forbidden crate set (for example a helper crate pulling in sqlx/axum).
for package_name in kernel:
    tree = subprocess.check_output(
        [
            "cargo",
            "tree",
            "--locked",
            "-p",
            package_name,
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ],
        text=True,
    )
    for line in tree.splitlines():
        parts = line.strip().split()
        if not parts:
            continue
        name = parts[0]
        if name in forbidden_normal:
            fail(
                f"transitive normal dependency of {package_name} is forbidden: {name}"
            )

print(
    "kernel boundaries valid: "
    + ", ".join(kernel)
    + " (no server/CLI-UI/sqlite deps; acyclic direction; CLI -> client only)"
)
PY
