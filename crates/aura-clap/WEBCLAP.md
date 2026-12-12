# WebCLAP (experimental)

AURA emits a **wasm32** CLAP module that a WebCLAP host (browser or native
bridge) loads as `module.wasm` inside a `.wclap` bundle.

| Layer | Source |
|-------|--------|
| Author path + ship status | this file |
| Background research (2026-12-07+) | [`docs/webclap-research.md`](../../docs/webclap-research.md) (local / not on remote) |
| Neutral Spec notes | [free-audio/web-clap](https://github.com/free-audio/web-clap), [geraintluff/wclap-cpp](https://github.com/geraintluff/wclap-cpp) |
| openDAW catalog flavor | [andremichelle/open-webclap](https://github.com/andremichelle/open-webclap) |

The ABI is still moving. AURA ships the **plugin-side minimum** first (headless
DSP). openDAW UI/panel rules are design constraints for the next layer, not
implemented yet.

## Exports

| Export | Kind | Role |
|--------|------|------|
| `memory` | memory | Host R/W process buffers in **plugin** linear memory (**export** path) |
| `__indirect_function_table` | table | Host invokes CLAP callbacks via funcref |
| `clap_entry` | global | Static `clap_plugin_entry` |
| `malloc` / `free` | func | Host scratch in plugin memory (`aura-clap` wasm heap, 16-byte aligned) |

## Author path

1. Plugin `build.rs`: `aura_build::emit_webclap_link_args()` (no-op off wasm32).
   In-tree smokes already call it.
2. Build / install:

```bash
# --web and --webclap are aliases
cargo aura build --web -plug smoke-gain
cargo aura build --webclap --release -plug smoke-gain

# install → target/webclap/  (override: WEBCLAPINS / WEBCLAP_PATH)
#   <Display>.wclap/module.wasm
#   <Display>.wclap/index.html   (headless stub)
#   <Display>.wclap/LICENSE
#   <Display>.wclap.tar.gz
cargo aura install --web --release -plug smoke-gain
```

Raw cargo:

```bash
cargo build -p smoke-gain --no-default-features --features clap \
  --target wasm32-unknown-unknown --profile release-webclap
```

## What ships today

- **DSP + CLAP entry** without a desktop GUI backend.
- **Target:** `wasm32-unknown-unknown` (no WASI imports required for headless DSP).
- **Memory:** module **exports** `memory`. Hosts that require an *import* need
  their own instantiate glue.
- **Host model:** single-threaded AudioWorklet / bridge. Plugin must not start
  threads. SharedArrayBuffer is host infrastructure, not a plugin requirement.
- **Panic:** `release-webclap` → `panic = "abort"` (smaller wasm; no
  `catch_unwind` across the browser ABI).
- **GUI:** not supported. `clap.gui` does not claim Win32/Cocoa/X11 on wasm32.
  Bundle ships a stub `index.html` only so openDAW-shaped packs unpack.
- **Denormals:** no FTZ/DAZ in wasm. AURA DSP uses `flush_denormal` in
  filters/delays; custom loops must do the same.
- **Params / process:** same AURA CLAP path as native. openDAW maps values
  **linear** and shows the raw number — prefer units the UI shows (dB, Hz, %).

## Verify

```bash
./tools/webclap-check.sh   # needs rustup target wasm32-unknown-unknown
```

Expect exports: `memory`, `__indirect_function_table`, `clap_entry`, `malloc`,
`free`. Release `smoke_gain.wasm` is ~160 KiB class.

## Limits / not implemented

| Topic | Status |
|-------|--------|
| Filesystem `load_preset_from_file` | Rejected on wasm32 — factory presets or `load_state_with_context` |
| Slint / aura-baseview in browser | Not wired — openDAW expects HTML webview, not desktop Slint |
| `clap.webview/3`, `opendaw.device-panel/1` | Not implemented |
| Frames page↔DSP protocol | Not implemented |
| Fixed few-byte state layout (openDAW undo/collab) | AURA v2 is versioned, not fixed-layout |
| Node `check.mjs` process/state/timing host | Export table only |
| Browser / openDAW process() smoke | Not run in CI |
| Memory **import** path | Export only |
| wasm SIMD default (`+simd128`) | Optional author flag |
| VST3 / LV2 wasm | Out of scope |

## openDAW learnings (design constraints)

Source: [open-webclap](https://github.com/andremichelle/open-webclap)
`docs/building-for-opendaw.md`, plain-CLAP synth ports (Helm, coopiano), Rust FX
port SC Dark. Full notes: [`docs/webclap-research.md`](../../docs/webclap-research.md) (local / not on remote).

### Port paths (reference only)

| Path | Example | AURA relevance |
|------|---------|----------------|
| JUCE kit → `module.wasm` + `ui.wasm` | OB-Xf, Surge XT | **Non-goal** (no JUCE) |
| Plain CLAP + HTML page | **Helm**, coopiano, Oxo | **Natural AURA path** (`export!` + later HTML) |
| Rust/NIH + HTML | SC Dark | Closest Rust peer; they use `wasm32-wasip1` |

AURA keeps one `PluginLogic`/DSP. Web is a **runtime target**, not a fourth
format wrapper. Desktop Slint stays desktop; openDAW UI is a separate HTML
layer if/when we ship catalog plugins.

### Bundle and ABI (openDAW checklist)

When targeting openDAW Studio catalog:

1. `module.wasm` + real `index.html` + `LICENSE` → `.wclap.tar.gz`
2. WASI-only imports if any libc/fs/time is used; no wasm threads
3. `clap.gui` with `CLAP_WINDOW_API_WEBVIEW` + `clap.webview/3` (`get_uri`)
4. Device panel: features `opendaw:device-panel` and
   `opendaw:device-panel-width:<w at 176px>`; extension `opendaw.device-panel/1`;
   layout at **176 px** height, no outer frame (host draws the device chrome)
5. Host-owned gestures: report `param-hovered`; **no** page double-click /
   right-click / value wheel / pointer lock; one drag = one gesture = one undo
6. Page↔DSP: binary little-endian frames via `postMessage`; page polls (~rAF /
   ≤1×/frame); plugin never pushes unasked; aggregate meters between polls
7. State: versioned + **fixed layout** so an edit changes few bytes (AURA v2
   blob is suboptimal here — design when catalog-ready)
8. Params: linear host mapping + units the panel shows; `value_to_text` still
   for other hosts
9. Speed: measure SIMD; flush denormals; sleep when silent; `frames_count` 1..128,
   apply PARAM_VALUE at sample offset
10. Test ladder: Node `check.mjs` → open-webclap site `?local` / test-host →
    openDAW Studio Import

### Instruments / synths (from Helm et al.)

- Note on/off **sample-accurate**; always pair offs; mode changes emit offs at
  that sample
- Sleep the engine with no voices
- Factory patches as bundle assets when hosts do not hit AURA factory-preset API
- Heavy editor state (mod matrix) via frames, not only `clap.state`
- Expensive non-realtime work: slice across audio callbacks if needed (coopiano)

### AURA next steps (ordered)

1. Host-load proof: `smoke-gain.wclap.tar.gz` in openDAW Import or open-webclap
   test-host / browser-test-host
2. `smoke-synth` HTML mini-panel + device-panel features + frames for a few params
3. Optional fixed-layout state codec for undo-friendly edits
4. Node check adapted from Helm/Note Lab (`process`, state bytes, timing)

## Code map

| Piece | Location |
|-------|----------|
| wasm malloc/free | `crates/aura-clap/src/wasm.rs` |
| link args helper | `crates/aura-build` → `emit_webclap_link_args` |
| CLI `--web` / `--webclap` | `tools/cargo-aura` |
| profile `release-webclap` | root `Cargo.toml` |
| export proof | `tools/webclap-check.sh` |
