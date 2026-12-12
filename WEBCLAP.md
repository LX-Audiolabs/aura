# WebCLAP (experimental)

AURA can emit a **wasm32** CLAP module that a WebCLAP host (browser or native
bridge) loads as `module.wasm` inside a `.wclap` bundle.

Upstream intent / hosts:
- Neutral Spec notes: [free-audio/web-clap](https://github.com/free-audio/web-clap),
  [geraintluff/wclap-cpp](https://github.com/geraintluff/wclap-cpp)
- openDAW flavor: [andremichelle/open-webclap](https://github.com/andremichelle/open-webclap)
  (`.wclap.tar.gz` + optional webview page)

The ABI is still moving; AURA tracks the practical plugin-side minimum first.

| Export | Kind | Role |
|--------|------|------|
| `memory` | memory | Host reads/writes process buffers in **plugin** linear memory (export path) |
| `__indirect_function_table` | table | Host invokes CLAP callbacks via funcref |
| `clap_entry` | global | Static `clap_plugin_entry` (init / deinit / get_factory) |
| `malloc` / `free` | func | Host scratch buffers live in plugin memory (`aura-clap` wasm heap) |

## Author path

1. Plugin `build.rs` calls `aura_build::emit_webclap_link_args()` (no-op off
   wasm32). In-tree smokes already do this.
2. Build / install:

```bash
# --web and --webclap are aliases
cargo aura build --web -plug smoke-gain
cargo aura build --webclap --release -plug smoke-gain

# install → target/webclap/
#   <Display>.wclap/module.wasm
#   <Display>.wclap/index.html   (headless stub)
#   <Display>.wclap/LICENSE
#   <Display>.wclap.tar.gz       (tar of the folder; needs system tar)
# override root with WEBCLAPINS or WEBCLAP_PATH
cargo aura install --web --release -plug smoke-gain
```

Equivalent raw cargo:

```bash
cargo build -p smoke-gain --no-default-features --features clap \
  --target wasm32-unknown-unknown --profile release-webclap
```

## What ships today

- **DSP + CLAP entry** for plugins that build without a desktop GUI backend.
- **Target:** `wasm32-unknown-unknown` (no WASI imports required for headless DSP).
- **Memory contract:** module **exports** `memory`. Hosts that instead require
  an imported shared memory must provide their own instantiate glue; AURA does
  not emit a memory import today.
- **Host model:** single-threaded AudioWorklet / bridge. SharedArrayBuffer +
  threads are **not** required by the plugin.
- **Panic:** `release-webclap` uses `panic = "abort"` (smaller wasm; no
  `catch_unwind` across the ABI in the browser).
- **GUI:** not supported. `clap.gui` does not claim Win32/Cocoa/X11 on wasm32.
  Bundle still ships a stub `index.html` so openDAW-shaped packs unpack cleanly;
  webview / device-panel / frames protocol are **not** implemented.
- **Denormals:** no hardware FTZ/DAZ in wasm. AURA DSP already flushes
  denormals in filters/delays via `flush_denormal`; authors of custom loops
  must do the same.

## Limits / non-goals

| Topic | Status |
|-------|--------|
| Filesystem `load_preset_from_file` | Rejected on wasm32 — use factory presets or byte `load_state_with_context` |
| Slint / aura-baseview in browser | Not wired (openDAW expects HTML webview, not Slint) |
| `clap.webview/3`, `opendaw.device-panel/1` | Not implemented |
| Frames page↔DSP protocol | Not implemented |
| VST3 / LV2 wasm | Out of scope |
| Browser host process() smoke | Export table check only (`tools/webclap-check.sh`) |
| Memory **import** path | Export only (documented above) |
| wasm SIMD (`-C target-feature=+simd128`) | Optional author flag; not default |

## Verify exports

```bash
# needs rustup target wasm32-unknown-unknown
./tools/webclap-check.sh
```

Expected exports: `memory`, `__indirect_function_table`, `clap_entry`,
`malloc`, `free`. Release `smoke_gain.wasm` is ~160 KiB class today.
