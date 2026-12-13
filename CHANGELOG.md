# Changelog

All notable changes to **AURA** (framework workspace) are documented here.

Format based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versioning: [SemVer](https://semver.org/).

## [Unreleased]

## [0.18.1] - 2026-12-13

### Migration from 0.18.0

- Additive API: optional `PluginLogic::web_editor() -> Option<WebEditor>`.
  No state or param-ID change. Update `lx-aura` / `lx-aura-*` together from
  `0.18.0` to `0.18.1`.

### Added

- **WebCLAP Open UI (experimental):** second webview page, separate from the
  openDAW device panel.
  - `WebEditor { uri, width, height }` + `PluginLogic::web_editor()` (default
    `None`). `clap.webview/3` `get_uri` is the editor page, else the panel.
    `opendaw.device-panel/1` `get_uri` stays the panel.
  - wasm `clap.gui` accepts **floating and embedded** webview when a panel or
    editor opts in. Desktop still rejects floating.
  - `clap.gui` size / aspect follow the editor design size when set (smoke-gain
    320×220).
  - `cargo aura install --web` packs `web/editor.html` plus optional `ui.js` /
    `ui.wasm` / `ui_bg.wasm`. Fail-hard if sources contain `web_editor` without
    `web/editor.html`.
  - `PluginLogic::web_message` (default `None`): plugin-specific webview bytes
    on the main thread. `Some(reply)` goes out via host `clap.webview.send`.
    `None` keeps kit frames 1–7 (POLL/BEGIN/SET/END/HOVER).
  - smoke-gain: `web_editor()` + `web/editor.html` + crate `smoke-gain-web-ui`
    (Slint-Wasm, not linked into `module.wasm`). Build: `tools/webclap-ui.sh`.
    Lane panel unchanged. Scaffold `new --web` stays panel-only; Open UI is opt-in.

### Fixed

- wasm Open UI no longer shares the 176 px panel URI and size with `clap.gui`.

## [0.18.0] - 2026-12-13

### Migration from 0.17.2

- Additive API: optional `PluginLogic::web_device_panel()` (default `None`) and
  new crate `lx-aura-webclap`. No state or param-ID change. Update `lx-aura` /
  `lx-aura-*` together from `0.17.2` to `0.18.0`.

### Added

- **WebCLAP (experimental):** wasm32 CLAP modules for headless DSP.
  - `aura_build::emit_webclap_link_args()` / `WEBCLAP_CDYLIB_LINK_ARGS` export
    `clap_entry`, `malloc`/`free`, and a growable function table on wasm32.
  - `cargo aura build|install --web` (alias `--webclap`) → target
    `wasm32-unknown-unknown`, features `clap` only. Release profile
    `release-webclap` (`opt-level=s`, `panic=abort`). Install writes
    `Name.wclap/{module.wasm,index.html,LICENSE}` plus `Name.wclap.tar.gz`
    under `WEBCLAPINS` or `target/webclap/`.
  - In-tree smokes call the link helper from `build.rs`.
  - Export proof: `tools/webclap-check.sh`. Local notes: `docs/webclap.md`.
  - CI: wasm32 `cargo check` on smoke plugins + export table check.
- **WebCLAP openDAW mini-panel (experimental):**
  - Crate `lx-aura-webclap`: LE frames codec + kit assets `panel.js` /
    `panel.css`.
  - Opt-in `PluginLogic::web_device_panel() -> Option<WebDevicePanel { uri,
    width_at_176 }>`. wasm aura-clap claims `CLAP_WINDOW_API_WEBVIEW`,
    `clap.webview/3`, features `opendaw:device-panel` +
    `opendaw:device-panel-width:<w>`, extension `opendaw.device-panel/1`.
  - Page frames (POLL/BEGIN/SET/END/HOVER) → `ParamEventQueue`; status blob
    `u8 type, u8 count, (u32 id + f64 plain)*`. Hover reports host
    `param-hovered` when present. `get_resource` returns false.
  - `cargo aura install --web` packs `web/index.html` + kit when present;
    else headless stub. Smokes: gain width 120 (Gain + Bypass + Peak), synth
    width 120.
- **WebCLAP author path:** `cargo aura new|init|add --web` (alias `--webclap`)
  scaffolds a wasm-ready plugin:
  - smoke-shaped Cargo (`clap` default; Slint / `lx-aura-editor` optional behind
    `backend-wgpu` / `backend-gl`)
  - `build.rs` calls `aura_build::emit_webclap_link_args()`
  - `web_device_panel()` + `web/index.html` (kit panel, `width_at_176` **70**;
    analyzer **120** for Trim + Peak columns)
  - analyzer: Trim interactive; Peak L/R display-only (POLL readouts)
- Docs: `docs/webclap.md` author steps; README / CLAP-GUIDE pointer.
- **WebCLAP kit widgets:** `AuraPanel` choice / choiceRow / parameter row /
  bool-toggle / meter (openDAW-shaped). smoke-gain: Bypass (`IS_BYPASS`, dry
  through) + Peak meter (−60..0 dB → 0..1).

### Changed

- `PluginLogic::load_preset_from_file` default rejects filesystem paths on
  `wasm32` (no host FS). Use factory presets or `load_state_with_context`.
- CLAP GUI does not claim Win32/Cocoa/X11 on `wasm32`. With
  `web_device_panel()` opt-in it claims webview instead; otherwise headless.
- `cargo aura install --web` **fails** when `web_device_panel` appears in
  `src/lib.rs` / `lib.rs` and `web/index.html` is missing (no stub). Headless
  crates without that substring still get the stub pack.
- Cargo 1.95 workspace lints: drop unused `lx-aura-test` from
  `[workspace.dependencies]` (crate stays a member; scaffold still path-deps it),
  drop unused `workspace.package.description`, inherit `[workspace.lints]` in the
  two `aura-baseview` example crates.

### Fixed

- WebCLAP `webview.receive`: host `clap.webview` required only for POLL
  (`send`); BEGIN/SET/END/HOVER apply without it.
- CLAP `has_editor` is Slint-only again; GUI/`clap.gui` gates use
  `has_editor || has_web_panel`.

### Warnings

- **WebCLAP stub pack:** `cargo aura install --web` without `web/index.html`
  still packs a headless stub while wasm can advertise
  `opendaw:device-panel` if `web_device_panel()` is set. CLI prints a loud
  warning; add `web/index.html` (+ kit) for a real panel.

## [0.17.2] - 2026-12-10

### Migration from 0.17.1

- Additive DSP API only. No state or param-ID change. Update `lx-aura` /
  `lx-aura-*` together from `0.17.1` to `0.17.2`.

### Added

- Exported `aura_dsp::oscillator::polyblamp` (slope residual) next to `polyblep`,
  with the same finite/`dt` guards so plugins can AA custom ramps and sync breaks.
- `aura_dsp::oscillator::polyblamp4` / `polyblep4`: 4-point PolyBLAMP / PolyBLEP
  residuals (Esqueda / Välimäki / Bilbao DAFx-16 Table 1; BLEP = d/du BLAMP).
  Free kernels only; built-in oscillator waveforms stay on 2-point.

## [0.17.1] - 2026-12-10

### Migration from 0.17.0

- No API or state change. Update `lx-aura` / `lx-aura-*` together from
  `0.17.0` to `0.17.1`.

### Changed

- `FtzDazGuard` writes MXCSR with `stmxcsr`/`ldmxcsr` instead of deprecated
  `_mm_setcsr`. Hardware FTZ+DAZ stays on at the x86_64 callback edge so
  decaying IIR cannot stall the audio thread. rustc still documents changing
  the DAZ bit around ordinary Rust FP as immediate UB; AURA accepts that as
  the same host-callback hole as JUCE `ScopedNoDenormals`. The CSR sequence
  does **not** define `PluginLogic::process`. Incoming rounding/masks are
  preserved (`old | 0x8040`). Drop restores the captured MXCSR, including on
  panic. Tests no longer mutate MXCSR from ordinary Rust.

### Fixed

- Wheel events used position `(0, 0)` instead of the last cursor position.
  Scroll hit-testing (Flickable, ListView, overlays) was dead except at the
  top-left. `baseview` has no wheel coordinates; AURA already tracks the
  cursor for clicks — wheel now uses that too.
- `CursorLeft` was ignored, so Slint never got `PointerExited`. Hover
  (highlights, tooltips) stuck after the cursor left the plugin window.
- Pixel wheel deltas were forwarded as physical pixels. Slint wants logical
  pixels; HiDPI (macOS trackpad) scrolled too fast. Divide by content scale.

## [0.17.0] - 2026-12-08

### Migration from 0.16.x

- Update `lx-aura` / `lx-aura-*` together from `0.16` to `0.17`.
- `#[param]` no longer sets `ParamFlags::CHUNKED` by default. Sample-accurate
  `PARAM_VALUE` splits need `#[param(chunk = true)]` (bypass, sequencer on).
- `PARAM_MOD` never splits. Last mono amount applies at block start, even on
  a CHUNKED param.
- `aura-core` helpers `is_split_event`, `split_points`, `split_points_into`,
  `apply_non_chunked`, and `apply_at_time` take `&ChunkedIds` instead of
  `&[ParamInfo]`. `PluginLogic` is unchanged. Plugin authors on the umbrella
  crate do not change process code.

### Changed

- CLAP process splitting is opt-in. `ParamFlags::CHUNKED` defaults off
  (`#[param(chunk = true)]` to enable). `PARAM_MOD` never splits; last
  mono amount applies at block start. `PARAM_VALUE` on a CHUNKED param
  still splits sample-accurately. CHUNKED id lookup is O(1).
  Hosts that flood `PARAM_MOD` (Bitwig) no longer 1-sample-chunk
  `process()`. Opt in for edges (bypass, sequencer on).

## [0.16.1] - 2026-12-05

### Changed

- Native Linux VST3 is a ship path (`ModuleEntry` / X11 embed,
  `Contents/x86_64-linux/`, install to `~/.vst3`). Same plugin source as
  Win/mac; Linux needs a Linux (or Zig-cross) link, not a Windows `.vst3`.
  Linux host GUI smoke is still open.
- LV2 remains a reduced Linux wrapper (first bus layout, no CHUNKED,
  TTL/URI). Treat it as **WIP**, not a product ship path.

### Fixed

- VST3 `setProcessing` now calls `PluginLogic::start_processing` /
  `stop_processing` on the edge. `setActive(false)` calls `deactivate`
  before dropping DSP. `apply_loaded_state` stays CLAP-only (main-thread
  race against `process`).

### Removed

- Unused `aura_dsp::fx::state_migration` nice-plug JSON parser. No LX
  plugin still loads those sessions.

## [0.16.0] - 2026-12-04

### Migration from 0.15.x

- Update `lx-aura` / `lx-aura-*` together from `0.15` to `0.16`. Path
  dependencies that pin `version = "0.15.0"` need the same bump. Refresh the
  consumer lockfile when using crates.io; path checkouts already resolve via
  the workspace version.
- **Default UI backend is wgpu**, not OpenGL.
  `lx-aura-baseview` / `lx-aura-editor` default feature is now
  `backend-femtovg-wgpu`. Downstream UI plugins must keep
  `default-features = false` on the editor and select exactly one backend:
  - wgpu (default ship path): feature `backend-wgpu` on the plugin crate,
    forwarded to `lx-aura-editor/backend-femtovg-wgpu`
  - OpenGL alternate: feature `backend-gl` → `backend-femtovg-gl`, plus
    `lx-aura/backend-gl` when shipping CLAP/VST3/LV2 so host IDs get the
    `-gl` suffix
  Enabling both backends on one target fails at compile time.
- Build/install both variants from one source:
  `cargo aura build --clap` (wgpu) and
  `cargo aura build --clap --backend gl` (OpenGL).
  GL artifacts are `Name-gl.clap` / `Name-gl.vst3` / `{name}-gl.lv2` with
  distinct `clap_id`, VST3 TUID seed, and LV2 URI. Treat them as separate
  host plugins forever (session/automation keys differ).
- There is **no runtime** wgpu↔GL fallback and no second codebase.
- Vendor / LV2 base URL is `https://lx-audiolabs.dev` (was `.com`). Existing
  LV2 hosts that already scanned the old URI need a manual migrate or both
  URIs during transition. Wire IDs `com.lx-audiolabs.*` are unchanged.
- `ParamEventQueue` is no longer `RefUnwindSafe`. Do not hold it across
  unwind boundaries that required that auto-trait; the queue remains usable
  on the audio/main paths as before.
- Semver-checks with default features no longer see the GL-only modules
  (`open_gl_interface`, `GlInitError`, …). Those stay behind
  `backend-femtovg-gl`.
- CLAP active state loads call `apply_loaded_state` at the next audio boundary;
  suspended loads apply it synchronously. Custom hooks must tolerate this
  timing. These fixes introduce no state-envelope or parameter-ID migration.

### Added

- `EditorBridge::notify_param_edit(id, plain)` lets products with an ordered
  command transport notify CLAP automation without writing parameter mirrors.
- Compile-time renderer switch: `cargo aura build --backend wgpu|gl`.
  wgpu is the plugin default; `--backend gl` ships a second binary
  (`Name-gl.clap` / `Name-gl.vst3` / `{name}-gl.lv2`) with distinct host IDs
  (`clap_id`, VST3 TUID seed, LV2 URI) so both can sit in the same host folder.
  Same plugin source, no runtime fallback.
- `lx-aura-baseview` / `lx-aura-editor` default renderer is now `backend-femtovg-wgpu`.
  OpenGL remains `backend-femtovg-gl`.

### Changed

- Release plugin builds use the `release-plugin` profile with thin LTO,
  one codegen unit, stripped symbols and host-safe panic unwinding.
- Vendor / LV2 base URL is now `https://lx-audiolabs.dev` (was `.com`). Workspace
  `homepage` points there; GitHub remains the `repository` URL.

### Fixed

- CLAP editor parameter events and command readback requests explicitly wake
  processing. Active state loads also request processing so sleeping plugins
  consume their deferred state handoff.
- CLAP active state loads defer the mutable DSP hook to the next audio
  boundary. State save/load accesses a separate shared handle instead of
  borrowing the processing instance; suspended loads remain synchronous.
- Removed callback allocations for disabled tuning and cached CLAP/VST3 bus
  layouts and CLAP/LV2 parameter metadata outside audio processing.
- Replaced the VST3 runtime mutex with nonblocking exclusive ownership. Concurrent
  runtime access fails immediately; latency and tail queries read atomic caches.
- CLAP GUI automation now drains without locking or freeing memory. Rejected host
  events retry in order. After FIFO saturation, registered parameters coalesce
  to their latest value and balanced gesture state for the queue's lifetime.
- Bounded wrapper MIDI, UMP and note buffers. Overflow uses note-release recovery
  instead of growing storage or forwarding incomplete note streams. Recovery
  output is subject to host output capacity. Standalone buffers remain unbounded
  unless callers opt in with `set_limit`.
- LV2 processes blocks above 8192 frames in bounded chunks with rebased MIDI
  events and preserved output timestamps. Sorted event insertion uses an append
  path; CLAP automation visits only events at the current split boundary.
- Audio callback panic fences record failures without additional stderr logging.
  Rust panic hooks and unwinding remain outside the realtime guarantee.
- CLAP note output keeps the author's `port_index` on On/Off/Choke/End instead of
  rewriting it to the wildcard `-1`. Overflow recovery chokes stay unspecified.
- Host rejection of CLAP note output reports `CLAP_PROCESS_ERROR` and emits a
  best-effort wildcard choke. Equal-time note Off/Choke/End insert before On.
- CLAP segment `process` now advances transport beats/seconds from the host-block
  origin and applies timed `CLAP_EVENT_TRANSPORT`. `ProcessContext.block_offset`
  is the host-block sample origin of the current segment.
- `ProcessContext::request_param_rescan` and `EditorBridge::request_param_rescan`
  ask the host for `CLAP_PARAM_RESCAN_VALUES` on the main thread with no
  automation or gesture echo.
- `PluginLogic` now has default `start_processing`, `stop_processing`,
  `deactivate`, and `apply_loaded_state` hooks. CLAP calls them on the matching
  lifecycle edges. Start/stop hooks run under the realtime panic fence.

### Tests

- Added allocator counters around complete CLAP, VST3 and LV2 callbacks, plus
  regression coverage for output rejection, event saturation, runtime contention
  and LV2 blocks larger than the prepared scratch buffer.

## [0.15.0] - 2026-11-28

### Migration from 0.14.x

- Update `lx-aura` / `lx-aura-*` dependency requirements together from `0.14`
  to `0.15` when adopting the release. Path dependencies with an explicit
  `0.14` version requirement also need updating. Refresh the consumer lockfile
  to select the published 0.15.0 crates.
- `aura_dsp::fx::FtzDazGuard` now re-exports the shared core guard. Existing
  imports, `new`, `Default`, and scope-based restoration remain available, but
  the type is intentionally `!Send` and `!Sync`. Create and drop it inside the
  same audio callback/thread; remove it from state that must cross threads.
  This safety restriction and type relocation are accepted breaking changes,
  covered by the pre-1.0 minor bump to 0.15.0.
- `DspError` preserves the five variants' binary Serde ordering from published
  0.14.6. `InvalidFilterParameters` is appended; future variants must also be
  appended. Code using variant names needs no migration. Unpublished checkouts
  with the inserted-first variant used a different binary ordering; do not mix
  serialized errors from those checkouts with released encodings.
- DSP changes below can alter existing presets' sound; compare product renders
  before upgrading. No new project-state schema or parameter-ID change is
  introduced by the enum-order correction or guard versioning decision.

### Added

- Added `CLAP-SUPPORT.md`: source-checked extension/factory/event coverage,
  explicit limits and opt-ins, fresh five-plugin validator results, and a host
  matrix that distinguishes historical reports from unverified behavior.

- Added local `cargo aura validate`: delegates to `clap-validator validate` on
  PATH, preserving arguments, inherited output and numeric exit status without
  rebuilding plugins. `doctor` now reports the executable path and version.
  Documented the maintainer fork's checked installation revision.

- Added path-only `aura-docs` tests: compile README/CLAP-GUIDE Rust examples
  directly with rustdoc and reject example drift. Forgejo PR CI runs the central
  examples on every PR and workspace doc-tests on code changes.

- Added `Oversampler2xIir::process_block_with`: fixed contiguous f32 scratch,
  one doubled-rate block callback per chunk, no wrapped MAC indexing or guards
  inside the allpass kernel. Legacy FIR/sample-callback numerics stay unchanged.
- Added block DC processing, scaled block mixing and contiguous fractional delay
  tap snapshots. Processing uses fixed/previously allocated storage only.

- Added allocation-free, state-preserving `set_sample_rate` to `BiquadFilter`,
  `StateVariableFilter`, `MoogLadder`, and `SteinerParkerFilter`. Invalid rates
  or a cutoff at/above the new Nyquist fail without changing the filter.
- Added opt-in `Oversampler2xIir`: f32 polyphase allpass 2x conversion with
  compatible sample closures, in-place block processing, fixed storage and
  3-host-sample impulse-peak latency (frequency-dependent group delay).
  Existing `Oversampler2x` FIR numerics are unchanged.

- Added caller-controlled `aura_dsp::oversampling::Oversampler2x`: halfband FIR
  interpolation/decimation with allocation-free processing and reset, explicit
  63-sample latency, and 4x composition. Included driven-tanh alias measurements
  against an independent 4x reference; existing filter APIs remain unchanged.

### Changed

- DSP house style: block-first contiguous f32 audio/state, f64 only for
  coefficient/cutoff preparation, boundary validation and callback-scoped
  denormal mode. Recursive IIR/nonlinear work stays scalar where dependencies
  require it; existing legacy scalar kernels are documented exceptions.
- `BiquadFilter` and `fx::Biquad` now use endpoint-aware f32 delta TDF-II state
  with f64 coefficient design. Small denominator terms are retained near DC and
  Nyquist; transfer functions and history are preserved, rounding changes.
  Block invalid/overflow recovery now silences/resets the entire block.
- CLAP/VST3/LV2 wrappers set/restore FTZ/DAZ once per x86_64 callback. The existing
  `fx::FtzDazGuard` is re-exported from core and cannot move between threads.

### Fixed

- Restored published `DspError` binary variant indices by appending the new
  filter error. Added fixed bincode fixtures for encoding and decoding all five
  previously published variants.

- Preserved Steiner-Parker low-cutoff DC gain with double-precision coefficients
  and recursive state; public sample and parameter APIs remain `f32`.
- Clarified that the Steiner-Parker nonlinear damping is a sign-dependent
  heuristic, not a circuit-validated model, and has no internal antialiasing.

### Changed

- Applied first-order ADAA only to the Moog final-stage saturator using the
  exact primitive of its existing rational tanh curve, preserving the four
  cascade stages and static transfer curve. Added finite/high-drive and alias-energy
  regression tests. ADAA adds frequency-dependent smoothing to the saturation
  and feedback; it does not eliminate all aliasing or promise sample identity.

- Updated `clap-sys` to 0.6.0 (CLAP 1.2.10; `clap_plugin_tuning_t` renamed to
  `clap_plugin_tuning`).

## [0.14.7] - 2026-11-24

### Fixed

- Corrected oscillator PolyBLEP symmetry/DC, DSF Nyquist partial limits,
  phase-distortion neutral shape and wavefolder zero-drive behavior.
- Fixed MS-20 filter instability and disconnected high-pass resonance;
  improved low-cutoff biquad precision and predictive-ladder cutoff tuning.
- Hardened filter parameter validation and state recovery, removed logging
  from shared DSP validation, and added allocation-free filter parameter errors.
- Prepared soft-saw tables before rendering and limited harmonics by pitch;
  corrected triangle generation and hard-sync timing/discontinuity handling.
- Added DSP regressions for stability, DC, spectral aliases and parameter edges.

These fixes intentionally change affected oscillator/filter output. Public DSP
entry points remain available; existing presets can sound different.

## [0.14.6] - 2026-11-24

### Changed

- Updated locked transitive dependencies `clipboard-win` to 5.4.3 and
  `async-executor` to 1.14.1, replacing yanked versions without changing Slint
  or baseview versions.
- Hidden editors skip poll work; first draw after show catch-up syncs host params.
- Software rendering uses VSync on Windows.

- Idle plugin editors no longer present every frame; they redraw on damage or request.
- Updated Slint to 1.19.0 and raised the minimum supported Rust version to 1.95.
- Updated baseview to 0.4.2 and adapted window polling and redraw scheduling.

### Added

- Opt-in `ProcessStatus::Sleep` maps to `CLAP_PROCESS_SLEEP` only when every
  process chunk sleeps; VST3/LV2 and offline test helpers accept it without suspension.
- CLAP `RemoteControlsPage` overrides (max 8 `param_ids`; extras dropped), MIDI2 note-on/off
  bridging with 16-bit velocity when `ProcessContext.notes` stayed empty, opt-in state-context
  and parameter context-menu hooks (GLOBAL + param targets), and editor track-info polling.
- `smoke-synth` CLAP note-name table; `aura-clap` docs for note names, param indication,
  MIDI dialect support, state context, remote controls, and host menus.

### Fixed

- Baseview HiDPI sizing now matches Slint's `f32` multiplication and truncation,
  keeping the child window and renderer pixel sizes aligned at fractional scales
  (e.g. 990 × 670 at 125% becomes 1237 × 837). This prevents grey FemtoVG/wgpu editors.
  Regression verified failing before the fix (395 at 125%: 494 vs Slint's 493),
  then passing all 5 library tests with
  `cargo test -p lx-aura-baseview --release --lib --no-default-features --features backend-femtovg-wgpu`,
  including 42 size/scale comparisons against `slint::LogicalSize::to_physical`.
  Reviewed editor open/resize and adapter geometry callers; CLAP/VST3 host-frame
  rounding and physical-to-logical conversions remain unchanged.
  Validation: `cargo fmt --all -- --check`, `git diff --check`, and release-library
  Clippy with the same backend/features and `-D warnings` passed. Meridian 1.11.8
  built in release mode from a temporary copy of `lx-audiolabs-analysis`, patched
  to local AURA 0.14.5 with Slint 1.19.0/baseview 0.4.2; the original catalog
  manifests, lockfile, vendor patch, and 990 × 670 design size were preserved.
  In a separate REAPER 7.75 Windows instance at 120 DPI (125%), the FemtoVG/wgpu
  UI visibly rendered; the native Baseview client measured 1237 × 837 pixels
  (host wrapper: 1238 × 838). No workspace-wide build/test run was performed.
- CLAP context menu: `GLOBAL` target no longer rejected; empty plugin entry list returns success.
- MIDI2→notes bridge gates on empty `notes` (not a pre-accept latch), so a soft-capped expression
  surface cannot block UMP fallback.
- `Reverb::set_size` — RT-safe room size in `[0, 1]` (0.5 = construction lengths,
  0 → 0.5×, 1 → 2× log₂); combs/allpasses preallocated 2×; non-finite no-op; no realloc.
- `DelayLine::capacity` — buffer length accessor for RT delay-length clamps.
- `Oscillator::new_with_seed` / `from_host_with_seed` / `reseed` — RT-safe white/pink/brown
  decorrelation (default seed 42 unchanged; `seed == 0` → `1`).
- `Waveform::{SawDown,Step3,Step4,Step8,Pyramid3,Pyramid5,Pyramid9}` for Helm OSC parity; `Waveform::Saw` remains rising.
- `LfoShape::{Step3,Step4,Step8,Pyramid3,Pyramid5,Pyramid9,SampleAndGlide}`; glide uses Helm's cosine interpolation. `SampleAndHold` remains unchanged.
- `filter::Ms20Filter` — 2-pole K35 (two TPT one-poles + nonlinear feedback; LP/HP; diode/OTA revisions).
- `filter::SteinerParkerFilter` — 2-pole Sallen-Key with three inputs and a tanh Q path.
- `filter::PolivoksFilter` — TPT SVF-family filter with in-loop slew and cutoff-scaled drive.

## [0.14.5] - 2026-11-11

### Fixed

- CLAP render mode stored as atomic CLAP render constants; GUI extension presence
  via `has_editor` flag; `params.flush` applies mono param events without
  allocating; destroy nulls `plugin_data` before drop so re-entry is safe.

## [0.14.4] - 2026-11-10

### Added

- `Reverb::set_decay` / `set_damping` — RT-safe live comb feedback/HF damp
  (non-finite no-op; no delay realloc).
- `DcBlocker` — one-pole DC blocker (`R` default 0.995; non-finite in → 0).
- `aura_dsp::tempo::{hz_from_tempo, phase_from_beats}` — BPM/division math for
  synced LFO/seq clocks (non-finite → 0 Hz / phase 0).
- `Lfo::{phase, set_phase, reset_phase}` — retrigger without rebuild; `set_frequency(0)`
  documented as stopped clock; non-finite `set_phase` ignored (no NaN poison).
- `ModRouteTable` / `ModRoute` — fixed-N RT mod routes by u16 id (legacy `ModMatrix` docs);
  non-finite depth/src skipped in `accumulate`; NaN depth → 0 on `new`.
- `ModRoute::scale` / `ModRoute::new_scaled` — route amount times destination range;
  old serialized routes default to scale 1.0.
- `blend_svf_outputs` — normalized LP/BP/HP mix from `SvfOutput` (non-finite → 0).
- `unison_voice_pan_gains` — pure per-voice pan from index/spread (index clamped).
- `SmoothRandom` — one-pole smoothed white noise mod source.

### Changed

- `baseview` `=0.3.4` → `=0.3.7` (Win32 VST3 first-load DPI hang fix, parent-resize
  after show). Stay on 0.3.x — 0.4.x draw/poll redesign is a separate migration.
- Dependency refresh within existing ranges: `realfft`, `ebur128`, `thiserror`,
  `criterion`, `copypasta`, `pollster`; example `softbuffer` 0.4.2 → 0.4.8.
- Docs: Oberheim SEM closed as product recipe (`soft_clip_tanh` → SVF → multimode
  blend); no dedicated SEM type.

## [0.14.3] - 2026-11-07

### Added

- `Oscillator::sample_offset` — waveform lookup at `phase + offset` without
  advancing phase, triangle integrator, or noise RNG (PM / hard-sync read).

## [0.14.2] - 2026-11-06

### Added

- `append_midi_as_notes` / `notes_or_midi` — MIDI fallback → CLAP notes (CC 120/123 choke).
- `note_split_points` — sample-accurate note walk for instrument `process`.
- `Oscillator::from_host` / `Adsr::from_host` — saturating init for host sample rates.

### Changed

- `cargo aura new/init` no longer writes `agal.toml`.
- Dropped `cargo aura mesh` and remaining agal hooks (doctor probe, README, gitignore).
- `smoke-synth` uses the helpers and splits audio at note offsets.

## [0.14.1] - 2026-10-16

### Added

- `export_clap!` — alias of `export!` (symmetry with `export_vst3!` / `export_lv2!`).

### Changed

- Slint **1.18.0 → 1.18.1** (patch: layout/repeater panics, Skia Vulkan close,
  interpreter two-way bindings, ComboBox min width).

### Fixed

- Docs: `ParamEventQueue` poison drop; clap-sys snapshot date; CLAP leftover
  table is product-triggered; editor README names `AuraSlintEditor` as the
  author skeleton.

## [0.14.0] - 2026-09-18

### Added

- `backend-femtovg-wgpu` — FemtoVG rendered via wgpu (Slint `renderer-femtovg-wgpu` +
  `unstable-wgpu-30`), surface from baseview raw-window-handle. Not the software blit path.
- Canonical feature names: `backend-femtovg-gl`, `backend-femtovg-wgpu`, `backend-skia`,
  `backend-software`.

### Changed

- Default renderer feature renamed to `backend-femtovg-gl` (still FemtoVG + OpenGL).
- Old names kept as aliases: `backend-femtovg` → gl, `backend-wgpu` → software,
  `backend-wgpu-vulkan` → software + Vulkan-only wgpu backends.
- `aura-editor` only requests baseview `GlConfig` when `backend-femtovg-gl` is enabled.
- `GlInitError` / `WgpuInitError` are aliases of the shared `InitError`.
- FemtoVG render errors are logged to stderr (per window; re-log on long streaks)
  instead of silently dropped.

## [0.13.0] - 2026-09-17

### Added

- `lx-aura-test` (`aura_test`) on crates.io — Tier C dev-dep helpers (state
  round-trip / process smoke). Same workspace version **0.13.0**.

### Changed

- Slint **1.17.1 → 1.18.0** (`slint`, `slint-build`, `slint-interpreter`,
  `i-slint-renderer-skia`, `i-slint-common`). 1.18 moves to `wgpu ^30`,
  matching the workspace `wgpu = "30"` pin — resolves the duplicate
  wgpu 28/29/30 in the dependency graph.
- Tier A+B: `publish = true` (first crates.io upload).

## [0.12.0] - 2026-08-29

### Added

- Host state **v2** envelope (`AURA` magic): params + `#[persist]` fields via
  `encode_state` / `decode_state`. Legacy v1 blobs still load. CLAP/VST3/LV2
  unchanged call sites — they already use the shared codec.
- `aura` root exports: `encode_state` / `decode_state` / `layout_at` /
  `NoteNameEntry` / Tuning helpers; prelude includes them + `MidiDialect` /
  `ParamFlags` / `Transport`.
- Feature `dsp` (default) for `aura-dsp` — params-only: `default-features = false`.

### Changed

- `ParamInfo::midi_map` / derive `midi_*` attrs: documented as **unused hints**
  (format wrappers do not implement host MIDI-learn bindings).
- `ProcessContext::clear_midi` → `clear_events` (clears midi/notes/ump in+out).
- Docs: automation timing per format; LV2 reduced subset; CLAP-oriented trait
  hooks labeled; derive requires `aura` umbrella.
- Tier A+B crates.io **prep** (metadata, READMEs, `NOTICE`, `docs/crates-io-prep.md`);
  `publish = false` at tag time — flipped true for crates.io upload of 0.12.0
  in a follow-up commit (`lx-aura-*`).

### Removed

- `PluginLogic::supports_in_place` — unused (CLAP never advertised an in-place
  pair). Revisit only if a product plugin needs it.

## [0.11.0] - 2026-08-29

### Added

- `BusLayout::with_aux` — one optional aux output bus (mirror of sidechain-in).
  `AudioBuffer::{main_output,aux_output,num_main_outputs,num_aux_outputs}`;
  `AudioConfig::aux_output_channels`. Wired through CLAP / VST3 / LV2.
- `smoke-aux` — stereo main + stereo aux smoke (main dry, aux = Send × main).
- `cargo aura preset list|pull` — list factory presets via CLAP discovery; pull a
  key to a v1 state blob (`aura-host --list-presets` / `--pull-preset` / `--out`).

### Fixed

- VST3 `getBusCount` now counts sidechain input and aux output buses (was always
  main-only), matching `getBusInfo` / arrangements.

### Removed

- `tools/aura-gui` — superseded by `cargo aura run` / `aura-host`; tree deleted.

## [0.10.1] - 2026-08-28

### Changed

- `aura-host`: bump `cpal` 0.15 → 0.18.2, `midir` 0.10 → 0.11, `libloading` 0.8 → 0.9.

### Fixed

- `aura-host`: adapt to cpal 0.18 (`device.description()`, `SampleRate` as `u32`,
  `StreamConfig` by value) so `cargo aura run --gui` builds again after the dep bump.
- `aura-preview`: inject package version from the nearest `Cargo.toml`, including
  inherited `version.workspace = true`.

## [0.10.0] - 2026-08-27

### Added

- `aura-host` Phase 1 complete: MIDI input (midir → queue → audio
  thread, dialect picked from `note-ports.preferred_dialect`), `--set
  <id>=<val>` via `params.flush` before `activate()`, `--list-midi` /
  `--midi-in <name>`, and the `clap.log` + `clap.thread-check` host
  extensions.
- `aura-host` Phase 2: `--gui` opens a Slint shell — output-device and
  MIDI-port pickers, param sliders (polling `params.get_value`, no output-event
  tracking needed), PC-keyboard note input, and a button for the plugin's own
  GUI. Device switching tears down and reopens the CLAP activation
  (`audio::Session`) instead of the CLI's block-forever `run()`. Host now also
  answers `clap.gui` and `clap.params`, and drains `request_restart` /
  `request_callback` from a 50 ms main-thread timer.
- `aura-host` Phase 3 (Windows): the plugin-GUI button now embeds the plugin's
  own window as a `WS_CHILD` of ours (`gui.create(is_floating=false)` +
  `gui.set_parent`), falling back to a floating top-level window
  (`plugin_gui.rs`, from Phase 2) only when the plugin doesn't support
  embedding. AURA's own plugins support embedding but not floating — verified
  live against `smoke-gain`/`smoke-synth`: the plugin's `aura-baseview` window
  ends up correctly nested inside our socket `HWND`, and closing tears both
  down cleanly.

### Fixed

- `aura-host` passed one `clap_audio_buffer` with `audio_inputs_count` set to
  the *channel* count — the same port-vs-channel confusion fixed on the plugin
  side in 0.9.6. A plugin with two input ports (`smoke-sidechain`: `in [2, 1]`)
  read past the end of the array. Now one buffer per declared port, on both
  sides. The audio callback also no longer allocates per block.

## [0.9.6] - 2026-08-25

### Fixed

- Windows CI `aura-shm` `cv_hub_isolation`: `relay_hub()` returned `None` and
  panicked. `shared_memory` can leave a `%TEMP%\shared_memory-rs` backing file
  after a failed `create()`, `yield_now` retries were too short, and
  `OnceLock<Option<Hub>>` cached that `None` for the process. Retry create/open
  with a short sleep, delete the leftover file when both fail, cache only a
  live hub.
- Bitwig (Win32 CLAP sandbox) abort when closing the plugin UI: Slint's
  `unregister_item_tree` `expect`s a live OpenGL context from inside
  `WM_DESTROY`. Bitwig tears the parent HWND down before `gui_destroy`, so
  `wglMakeCurrent` fails with `ERROR_INVALID_HANDLE` and the panic aborts
  the sandbox (`0xC000041D`). `ensure_current` now continues without a
  current context on that path (warn once per process); GL objects are
  reclaimed with the WGL context. Reload/re-open still worked — only close
  crashed, all plugins. `gui_destroy` is also fenced with `catch_unwind`.
- Leftover Slint window adapter after a panicked `Component::new()` was
  dropped on the *next* editor open, while a different GL/Skia context was
  current — `clear_next_adapter` now drops it immediately.
- CLAP/VST3 advertised stereo sidechain as extra *ports* (channel count
  used as port count, duplicate port ids). `BusLayout::input_port_count`
  counts main + optional sidechain as ports; Bitwig dry-passthrough routing
  no longer breaks.

## [0.9.5] - 2026-08-24

### Added

- `aura-clap`: note-name and param-indication CLAP extensions.
- `aura-dsp`: AR and AHDSR envelope generators with tests.
- `aura-dsp`: `size_scale` parameter on `MatrixFdn` for room-size delay scaling.

### Changed

- Dependabot: bump `rtrb` 0.3.4 → 0.4.0.

## [0.9.4] - 2026-08-23

### Fixed

- `aura-shm` `open_or_create`: retry `open()` briefly when losing the segment `create()` race instead of caching a transient `None` in the hub's `OnceLock` for the whole process. Under parallel `cargo test --workspace` this made `relay_hub()` return `None` → `cv_hub_isolation` panicked → poisoned `CV_TEST_LOCK` → `PoisonError` cascade into the other CV tests. Also hardens real parallel plugin instances opening the hub concurrently.
- CV tests lock `CV_TEST_LOCK` with `unwrap_or_else(PoisonError::into_inner)` so a single failure no longer poison-cascades into the others.

## [0.9.3] - 2026-08-23

### Fixed

- HiDPI editor scaling on hosts that never call `set_scale` (Bitwig on Win32): content scale stayed at `1.0` while the OS gave the per-monitor child a HiDPI backbuffer, so the FemtoVG viewport under-filled it — the UI rendered into a corner with grey margins. The editor now adopts the real OS DPI reported by baseview on open (host-silent path only), folded with UI zoom. Layout stays fixed at design logical size (uniform Slint scale, no reflow); no-op at 100% and when the host does drive scale.
- VST3: implement `IPlugViewContentScaleSupport` and apply host content scale in `getSize` / `onSize` / `checkSizeConstraint` (Win/Linux; macOS identity).
- Pedantic clippy warnings in `aura-shm` (CV publisher reads) and `aura-preview`.

## [0.9.2] - 2026-08-23

### Changed

- `baseview` `=0.3.0` → `=0.3.2` (Win32 destroy fix, X11 viewability/events; WGL path unchanged). 0.3.1 skipped (Linux `--release` `dbg!` breakage).

### Fixed

- FemtoVG `on_frame`: swallow transient render errors instead of returning `Err` (baseview closes the editor window on `on_frame` failure).

## [0.9.1] - 2026-08-23

### Fixed

- Keep the FemtoVG/WGL context current across frames (no per-frame `make_not_current`).
- Soft-fail when Windows returns OpenGL 1.1 (software loader) instead of a driver context.
- Aggressive early host/child size re-assert on Windows to reduce clipped plugin UIs.

### Changed

- Expose `UiZoom::host_scale`.

## [0.9.0] - 2026-08-22

### Added

- `aura-shm` CV channel: second OS segment `lxaudiolabs_cv_v1` (`CvHub` / `CvSlot`), generic `Hub<S>` shared with relay. Payload is 9 floats (`CV_LOCK`…`CV_RAND`: lock, gate, pitch, bus_a/b, eoc, env, lfo, rand). Analyse relay stays on `lxaudiolabs_lucent_relay_v7`.

## [0.8.0] - 2026-08-20

### Added

- CLAP `clap.tuning/2` (draft) / MTS-ESP host tuning support. Plugins opt in with `PluginInfo.supports_tuning` and query `ProcessContext.tuning.relative_offset(...)` / `should_play(...)` per note. Tuning selection events split the block sample-accurately; `PluginLogic::tuning_changed` is called when the host tuning pool changes.
- `TuningProvider::tuning_count` / `tuning_info` and corresponding `Tuning` accessors expose host tuning metadata (`clap.tuning/2` `get_tuning_count` / `get_info`).
- `aura-preview` control window: screenshot button.

### Changed

- Toolchain auf `stable` gestellt.
- Kleine Clippy-Korrekturen in `smoke-synth`, `aura-lv2` und `aura-gui`.

### Fixed

- Drop unused `dependencies.baseview.version` on `aura-baseview` (`workspace = true` already pins `=0.3.0`). Cargo warned on every `cargo aura` invocation.
- `aura-preview` control: larger status/path text on a dark bar (green/red status kept).
- `cargo aura add` / `add-ui`: register the new crate in workspace `Cargo.toml` `members`. agal / `cargo metadata` only see workspace members, so a scaffold-only plugin was invisible. Added plugin crates no longer emit a nested `[workspace]` table (Cargo: `multiple workspace roots`). `[[plugin]].crate` is the package name (for `-p`), not the members path.

## [0.7.2] - 2026-08-18

### Added

- `ProcessContext.ump` / `ump_out` — native MIDI 2 on the process path. CLAP writes `CLAP_EVENT_MIDI2` unchanged (per-note pitch bend, SysEx8, Flex stay); 7-bit `midi` is still the fallback image. VST3/LV2 lift MIDI 1 into type-0x2 UMP and down-convert `ump_out`.
- `NoteVoiceTable` — voice pool keyed by CLAP `note_id`. `apply` takes inbound notes/expressions; `mark_silent` + `flush_ends` emit `NOTE_END`. `aura-dsp::VoiceManager` stores `note_id` (`note_on_id` / `note_off_id`).
- `ProcessContext.notes_out` + `NoteEventKind::End` (`CLAP_EVENT_NOTE_END`). Plugins push generated notes (arp / seq) or voice-end; CLAP emits native note events, VST3/LV2 map On/Off/Choke to MIDI.

## [0.7.1] - 2026-08-18

### Fixed

- CLAP / VST3 / LV2 `process`: reuse activate-reserved scratch, write host outputs in place, and cap note/MIDI events (4096). Bitwig crashed once CLAP note expressions flooded the audio thread with per-block `Vec` allocs. CLAP `emit_midi_events` now pushes the full note/MIDI event (was header-only — host UB).

## [0.7.0] - 2026-08-17

### Added

- CLAP `clap.preset-load/2` (+ draft compat id): load a v1 state file, or a bundled factory preset by `load_key`. `PluginLogic::factory_presets` / `load_preset_from_file` (defaults keep existing plugins compiling). Non-empty factory list also registers `preset-discovery-factory/2` so hosts can index PLUGIN-location presets. smoke-gain ships Unity / Hot.

### Changed

- Drop `zune-core` exact pins (`aura-gui`, `cargo aura new` scaffold). 0.5.2 is yanked; 0.5.3 is the log-macro fix.
- Crate docs / `frameworks/aura` skill: AURA-owned derive identity (no truce branding on the author surface).

## [0.6.3] - 2026-08-17

### Fixed

- `Cargo.lock`: restore smashed `wayland-backend` dep list (`rustix 1.1.4` / `scoped-tls`) so cargo can parse the lockfile again (CI on `main` was red).

### Changed

- Stay on **`baseview` =0.3.0**. 0.3.1 does not compile Linux `--release` (`dbg!(&visibility_state)` vs `Debug` only under `debug_assertions`). Dependabot ignores 0.3.1; `aura-baseview` repeats the version so later patches are visible.
- `thiserror` 2.0.19 → 2.0.20, `zune-core` =0.5.1 → =0.5.3 (Dependabot #5 / #6).
- `aura-dsp::analysis`: removed product **vault** (MD frontmatter / `config.json` / AppData paths) and **`product_shared`** types. Those belong in product catalogs, not the framework. Portable SNAP FFT / meters / spectrum stay in AURA.
- README: public-facing quick start, status, workspace map; product plugins clarified as separate private catalog.
- Docs: hide internal DSP roadmap; drop broken links to private planning docs; rephrase product-boundary sections without private repo paths.

## [0.6.2] - 2026-08-11

### Added

- `aura-dsp` oscillator ports (fundsp MIT/Apache, in-tree): `DsfSaw` / `DsfSquare`, `SoftSaw` (`1/n²` table), `Pluck` (Karplus–Strong).
- `aura-dsp` filter ports: `filter::MoogLadder` (fundsp), `filter::PredictiveLadder` (InfiniteDSP ZDF).

### Fixed

- macOS: `cargo aura install --clap` ships a CFBundle (`Contents/MacOS/` + `Info.plist`) so clap-validator and hosts can load the plugin (was a flat Mach-O → "Could not open bundle").
- DSF matches fundsp `Dsf::tick` (spacing `d`, Nyquist-limited `n`, no bogus `(1−r)` gain).
- Pluck `set_frequency` recomputes gain from stored `gain_per_second`; delay uses `sr/freq − 1`.

### Changed

- One Moog only: dropped RK4 ladder from `synth::physical` (use `filter::MoogLadder` / `PredictiveLadder`).
- `physical` module is Karplus–Strong + waveguide only.

## [0.6.1] - 2026-08-11

### Changed

- **Ship matrix** (documented support / CI install targets):
  - **CLAP** — Linux, Windows, macOS (primary format)
  - **VST3** — Windows, macOS only (no Linux/Wine ship path)
  - **LV2** — Linux only
- Framework CI installs only the matrix formats per OS; Quality excludes `aura-lv2` off Linux.
- `cargo aura help` / `doctor` print the ship matrix.
- README: **CLAP first** section parallel to **Slint only** (motto + matrix table).

### Fixed

- Linux CI: install `libfontconfig1-dev` / related deps so cold-cache Slint-backed builds work.
- Windows CI: clap-validator path via `$RUNNER_TEMP` (unquoted `D:\a\_temp` was eaten by bash).
- macOS: `aura-editor` AppKit parent handle uses `NonNull` (rwh 0.6; `NonZero<*mut c_void>` does not compile).
- Workspace `rustfmt` clean so Quality `cargo fmt --check` passes.

## [0.6.0] - 2026-08-11

### Added

- `ProcessContext::midi_out` + `with_midi_out()` / `clear_midi()` — plugins can generate MIDI events.
- MIDI output flushed to the host by `aura-clap` (note-ports), `aura-vst3` (event output bus), and `aura-lv2` (MIDI atom output port).
- `BusLayout::sidechain_in` + `with_sidechain()` — one optional mono/stereo sidechain input bus per layout.
- `AudioBuffer` channel ordering `[main_in…] [sidechain_in…] [main_out…]` with `main_input()`, `sidechain_input()`, `num_main_inputs()`, `num_sidechain_inputs()`.
- `AudioConfig::sidechain_input_channels` + `with_sidechain_channels()`.
- `examples/smoke-midi-fx`: MIDI thru + transpose; clap-validator green (33 passed, 0 failed).
- `examples/smoke-sidechain`: stereo main + mono sidechain mix; clap-validator green (31 passed, 0 failed).
- **Sample-accurate automation (G17):** `aura_core::chunked_process` + CLAP process sub-block splits for `ParamFlags::CHUNKED` (default; opt out with `#[param(chunk = false)]`).
- **Mono param modulation (G18):** `Params::set_mod` / `FloatParam` mod amount; `PARAM_MOD` + `CLAP_PARAM_IS_MODULATABLE` flags; DSP effective = `clamp(base + mod)`.
- **`clap.tail` / `PluginLogic::tail_length`** + VST3 `getTailSamples` (G14 partial).
  `host_tail.changed` is invoked on the **audio thread** when active (CLAP thread rule).
- **`clap.render`** → `ProcessContext.process_mode` Realtime/Offline (G14 partial).

### Changed

- Workspace version bumped to `0.6.0` (public `BusLayout`/`AudioConfig` fields extended).
- CLAP process applies non-chunked param events at block start; chunked events at sample-accurate boundaries.

## [0.5.0] - 2026-08-09

### Added

- `cargo aura add-ui <name>`: scaffold a shared Slint UI crate under `crates/<name>/` — minimal theme + barrel, ready for custom components (like `lx-ui-slint`)
- `cargo aura build|install -plug <crate> [<crate>...]`: multi-plugin selector — builds/installs each named workspace member in turn
- `cargo aura install`: artifact now named after the plugin display name (from `aura.toml [[plugin]].name`) instead of the crate name

### Changed

- Workspace version bumped to `0.5.0`; retroactive SemVer changelog entries added for `0.1.0`–`0.4.0` (see [docs/versioning.md](./docs/versioning.md)).

### Product cutover

- lx-audiolabs-plugins catalog fully migrated to AURA: aether, equilibrium, lucent, lucent-relay, mensor, and meridian build, install, and host-smoke via `cargo aura` (CLAP release). The parallel truce framework path is deprecated for LX products. (mensor was renamed from aurum to avoid confusion with AURA.)

## [0.4.0] - 2026-08-08

### Added

- `aura-shm`: shared-memory ring-buffer crate for IPC between audio and UI processes
- `aura-editor`: typed `AuraSlintEditor` layer — plugins construct editors through a high-level builder instead of raw `aura-baseview`
- `aura-dsp` expanded: delay, dynamics, envelope, oscillator (core/sub/sync/unison), reverb, smoothing, wavetable, synth modules (additive, drum, FM, formant, granular, physical, subtractive, vocoder), acoustics, analysis, modulation, noise, tuning
- `aura-midi`: MIDI input routing to `ProcessContext` (CLAP, VST3, LV2)
- `smoke-synth`: example polyphonic synthesizer plugin demonstrating `aura-midi` + `aura-dsp`
- VST3 Bitwig host smoke green (smoke-gain) — recorded in roadmap status
- LV2 host smoke green (smoke-gain, 2026-08-08) — no LV2 UI by design; roadmap P1 closed

## [0.3.0] - 2026-08-08

### Added

- `aura-dsp`: new crate — oscillator, filter, EQ, dynamics, and effects primitives
- `aura-midi`: new crate — MIDI event types and `ProcessContext.midi` channel
- `aura-test`: new crate — state round-trip and process smoke-test helpers
- `aura-gui`: Slint project console (`cargo aura gui` → `tools/aura-gui`)
- `#[skip]` fields in `#[derive(Params)]` for product shared state (e.g. `Arc<SharedMeters>`)
- Host-boundary panic fence across CLAP, VST3, and LV2 wrappers

### Fixed

- `aura-params`: parse kHz/ms/pan text for CLAP `text_to_value`

## [0.2.0] - 2026-08-07

### Added

- `cargo aura new <name> --vst3 --lv2`: scaffold emits format feature lines + `export_vst3!` / `export_lv2!` (CLAP stays default)
- `cargo aura init [path]`: scaffold into an existing empty directory (name from dir, refuses overwrite)
- `cargo aura add <name>`: add a second plugin under `plugins/<name>/` and append `[[plugin]]` to `aura.toml`
- `cargo aura doctor`: probes toolchain, AURA path, clap-validator, and `agal` (info only)
- `new`/`init` accept `--kind <effect|effect-mono|analyzer>` — template surface for future kinds
- Shared scaffold engine (`tools/cargo-aura/src/scaffold.rs`, pure `files()` + unit tests) shared by `new`, `init`, and `add`
- `clap.remote-controls` populated from `ParamInfo.group`
- Mono/stereo bus layouts across CLAP, VST3, and LV2 (`bus_layouts()`)
- Plugin latency reporting for CLAP and VST3 PDC

### Fixed

- `aura-clap`: `state.load` now requests `clap_host_params.rescan(CLAP_PARAM_RESCAN_VALUES)` after a successful restore — clap-validator's state-reproducibility tests failed without it
- `smoke-gain`: `lv2_uri` aligned with `cargo aura install`'s fallback TTL
- `cargo aura install`: resolve target dir via `cargo metadata` — workspace-member plugins previously failed with "no build dir target\debug"
- Scaffold builds broke on fresh lockfiles: zune-core 0.5.2 ships empty log macros incompatible with zune-jpeg 0.5.15 (via slint-build) — scaffold now pins `zune-core = "=0.5.1"` until fixed upstream

### Docs

- `licensing-compliance.md` §3.3: VST3 checklist resolved — SDK is MIT since VST 3.8.0 (2025-10)

## [0.1.0] - 2026-08-07

First versioned baseline. Workspace was already `0.1.0` without tags/changelog;
this release records what `main` contains after the multi-format + UI pass.

### Added

- Framework core: `PluginLogic`, params surface, `aura-derive` (`Params` / `ParamEnum` + `*ParamId`)
- **CLAP** wrapper: factory, stereo, params, process, state, parented GUI (`clap.gui`)
- **VST3** wrapper: factory, process/params/state, `IPlugView` parented GUI, `.vst3` bundle install
- **LV2** wrapper: stereo + control ports, state blob, TTL + `.lv2` bundle install (no UI yet)
- Shared host-agnostic param state codec (`aura_core::state`)
- UI stack: `aura-baseview`, `aura-editor`, `aura-build` (`@aura` + Material 3–aligned `AuraTheme`)
- Tooling: `cargo aura` (`new` / `build` / `install` / `doctor` / `preview`)
- `aura.toml` `[install]` dir with env expansion (`%LOCALAPPDATA%`, etc.)
- In-tree **smoke-gain** example (CLAP Bitwig host smoke green)

### Notes

- Still open for “Basis fertig”: VST3/LV2 real-host smoke; optional LV2 UI; product cutover later
- Crates not published to crates.io (`publish = false`)

[Unreleased]: https://github.com/LX-Audiolabs/aura/compare/v0.18.1...HEAD
[0.18.1]: https://github.com/LX-Audiolabs/aura/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/LX-Audiolabs/aura/compare/v0.17.2...v0.18.0
[0.17.2]: https://github.com/LX-Audiolabs/aura/compare/v0.17.1...v0.17.2
[0.17.1]: https://github.com/LX-Audiolabs/aura/compare/v0.17.0...v0.17.1
[0.17.0]: https://github.com/LX-Audiolabs/aura/compare/v0.16.1...v0.17.0
[0.16.1]: https://github.com/LX-Audiolabs/aura/compare/v0.16.0...v0.16.1
[0.16.0]: https://github.com/LX-Audiolabs/aura/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/LX-Audiolabs/aura/compare/v0.14.7...v0.15.0
[0.14.7]: https://github.com/LX-Audiolabs/aura/compare/v0.14.6...v0.14.7
[0.14.6]: https://github.com/LX-Audiolabs/aura/compare/v0.14.5...v0.14.6
[0.14.5]: https://github.com/LX-Audiolabs/aura/compare/v0.14.4...v0.14.5
[0.14.0]: https://github.com/LX-Audiolabs/aura/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/LX-Audiolabs/aura/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/LX-Audiolabs/aura/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/LX-Audiolabs/aura/compare/v0.10.1...v0.11.0
[0.10.1]: https://github.com/LX-Audiolabs/aura/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/LX-Audiolabs/aura/compare/v0.9.6...v0.10.0
[0.9.6]: https://github.com/LX-Audiolabs/aura/compare/v0.9.5...v0.9.6
[0.9.5]: https://github.com/LX-Audiolabs/aura/compare/v0.9.4...v0.9.5
[0.9.4]: https://github.com/LX-Audiolabs/aura/compare/v0.9.3...v0.9.4
[0.9.3]: https://github.com/LX-Audiolabs/aura/compare/v0.9.2...v0.9.3
[0.9.2]: https://github.com/LX-Audiolabs/aura/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/LX-Audiolabs/aura/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/LX-Audiolabs/aura/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/LX-Audiolabs/aura/compare/v0.7.2...v0.8.0
[0.7.2]: https://github.com/LX-Audiolabs/aura/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/LX-Audiolabs/aura/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/LX-Audiolabs/aura/compare/v0.6.3...v0.7.0
[0.6.3]: https://github.com/LX-Audiolabs/aura/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/LX-Audiolabs/aura/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/LX-Audiolabs/aura/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/LX-Audiolabs/aura/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/LX-Audiolabs/aura/releases/tag/v0.5.0
[0.4.0]: https://github.com/LX-Audiolabs/aura/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/LX-Audiolabs/aura/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/LX-Audiolabs/aura/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/LX-Audiolabs/aura/releases/tag/v0.1.0
