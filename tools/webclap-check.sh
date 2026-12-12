#!/usr/bin/env bash
# Build smoke-gain for WebCLAP and assert required WASM exports.
# Needs: rustup target wasm32-unknown-unknown.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

TARGET=wasm32-unknown-unknown
PROFILE=release-webclap
PKG=smoke-gain
CRATE=smoke_gain
WASM="target/${TARGET}/${PROFILE}/${CRATE}.wasm"

echo "=== rustup target ${TARGET} ==="
rustup target add "${TARGET}" >/dev/null

echo "=== cargo build -p ${PKG} --web path ==="
cargo build -p "${PKG}" --locked \
  --no-default-features --features clap \
  --target "${TARGET}" \
  --profile "${PROFILE}"

if [[ ! -f "${WASM}" ]]; then
  echo "error: missing ${WASM}" >&2
  exit 1
fi

echo "=== exports (${WASM}) ==="
# CI Linux runners often ship `python3` only (no `python` shim).
if command -v python3 >/dev/null 2>&1; then
  PY=python3
elif command -v python >/dev/null 2>&1; then
  PY=python
else
  echo "error: need python3 or python to parse wasm exports" >&2
  exit 1
fi
"${PY}" - "${WASM}" <<'PY'
import struct, sys
from pathlib import Path

path = Path(sys.argv[1])
data = path.read_bytes()
if data[:4] != b"\0asm":
    sys.exit(f"not a wasm module: {path}")

def read_leb(buf, i):
    val = 0
    shift = 0
    while True:
        b = buf[i]
        i += 1
        val |= (b & 0x7F) << shift
        if not (b & 0x80):
            return val, i
        shift += 7
        if shift > 35:
            raise ValueError("leb too long")

# skip version
i = 8
exports = {}
while i < len(data):
    sid = data[i]
    i += 1
    size, i = read_leb(data, i)
    end = i + size
    if sid == 7:  # export section
        count, j = read_leb(data, i)
        for _ in range(count):
            nlen = data[j]
            j += 1
            name = data[j : j + nlen].decode("utf-8")
            j += nlen
            kind = data[j]
            j += 1
            idx, j = read_leb(data, j)
            kind_name = {0: "func", 1: "table", 2: "memory", 3: "global"}.get(kind, str(kind))
            exports[name] = kind_name
        break
    i = end

required = [
    ("memory", "memory"),
    ("__indirect_function_table", "table"),
    ("clap_entry", "global"),
    ("malloc", "func"),
    ("free", "func"),
]
missing = []
for name, kind in required:
    got = exports.get(name)
    if got != kind:
        missing.append(f"{name} (want {kind}, got {got!r})")
    else:
        print(f"  ok {name} ({kind})")

if missing:
    print("exports present:", sorted(exports.items()))
    sys.exit("missing: " + "; ".join(missing))

print(f"=== size {path.stat().st_size} bytes ===")
print("webclap-check: PASS")
PY
