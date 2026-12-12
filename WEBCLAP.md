# WebCLAP (experimental)

AURA can emit a **wasm32** CLAP module that a WebCLAP host (browser or native
bridge) loads as `module.wasm` inside a `.wclap` bundle.

Upstream intent: [free-audio/web-clap](https://github.com/free-audio/web-clap).
The ABI is still moving; AURA tracks the practical plugin-side minimum:

| Export | Kind | Role |
|--------|------|------|
| `memory` | memory | Host reads/writes process buffers in linear memory |
| `__indirect_function_table` | table | Host invokes CLAP callbacks via funcref |
| `clap_entry` | global | Static `clap_plugin_entry` (init / deinit / get_factory) |
| `malloc` / `free` | func | Host scratch buffers live in plugin memory (`aura-clap` wasm heap) |

## Author path

1. Plugin `build.rs` calls `aura_build::emit_webclap_link_args()` (no-op off
   wasm32). In-tree smokes already do this.
2. Build:

```bash
# headless DSP, no reserved GUI backend features
cargo aura build --web -plug smoke-gain
cargo aura build --web --release -plug smoke-gain

# install → target/webclap/<Display>.wclap/module.wasm
# override install root with WEBCLAPINS or WEBCLAP_PATH
cargo aura install --web --release -plug smoke-gain
```

Equivalent raw cargo (no `cargo-aura`):

```bash
cargo build -p smoke-gain --no-default-features --features clap \
  --target wasm32-unknown-unknown
# release size path:
cargo build -p smoke-gain --no-default-features --features clap \
  --target wasm32-unknown-unknown --profile release-webclap
```

## What ships today

- **DSP + CLAP entry** for plugins that build without a desktop GUI backend.
- **Host contract:** single-threaded process; shared linear memory; host owns
  the audio graph (AudioWorklet / bridge). SharedArrayBuffer + threads are
  **not** required by this path.
- **GUI:** not supported. `clap.gui` does not claim Win32/Cocoa/X11 on wasm32
  (would lie about a parentable surface). Web-UI / webview is a later host +
  product problem.

## Limits / non-goals

| Topic | Status |
|-------|--------|
| Filesystem `load_preset_from_file` | Rejected on wasm32 — use factory presets or byte `load_state_with_context` |
| Slint / aura-baseview in browser | Not wired |
| VST3 / LV2 wasm | Out of scope |
| Full DAW `process()` smoke in CI | Export table check only (`tools/webclap-check.sh`); no browser host yet |
| Official `.wclap` registry / tar.gz CDN | Host/bridge concern |

## Verify exports

```bash
# needs rustup target wasm32-unknown-unknown
./tools/webclap-check.sh
# or:
# cargo aura build --web --release -plug smoke-gain
```

Expected exports include `memory`, `__indirect_function_table`, `clap_entry`,
`malloc`, `free`. Release `smoke_gain.wasm` is ~160 KiB today.
