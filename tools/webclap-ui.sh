#!/usr/bin/env bash
# Build smoke-gain Open UI (Slint → ui.js + ui_bg.wasm) into examples/smoke-gain/web/.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/examples/smoke-gain/web"
rustup target add wasm32-unknown-unknown >/dev/null
cargo build -p smoke-gain-web-ui --target wasm32-unknown-unknown --release
wasm="$root/target/wasm32-unknown-unknown/release/smoke_gain_web_ui.wasm"
if [[ ! -f "$wasm" ]]; then
  echo "missing $wasm" >&2
  exit 1
fi
command -v wasm-bindgen >/dev/null || {
  echo "need wasm-bindgen-cli: cargo install wasm-bindgen-cli --locked" >&2
  exit 1
}
wasm-bindgen "$wasm" --target web --out-dir "$out" --out-name ui
echo "wrote $out/ui.js"
