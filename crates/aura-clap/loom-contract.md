# Loom CLAP contract — AURA fixes

Status: **implemented on branch** `fix/loom-clap-contract` (pending release).
Source: Loom P02 `docs/research/2026-11-30-aura-clap-contract.md` (checked
AURA 0.14.6). Re-checked this checkout **0.15.0** on 2026-11-30.
Do not add a Loom wrapper fork. Do not guess segment origin by counting
`process` calls.

`docs/` is gitignored; this file is the committed brief.

## Proven, leave alone

Bank 51 CHUNKED. Multiple CHUNKED splits in one host block. Incoming notes
(offset/channel/key). State save/load inactive + suspended. Host bank
automation emits no PARAM_VALUE/gesture echo. One note output port, dialect
CLAP, id 0.

## G1 — Segment transport (blocks Loom P07/P10)

**Bug:** `plugin_process` maps `process.transport` once and copies it into
every segment. `collect_input_events` ignores `CLAP_EVENT_TRANSPORT`.
48 kHz / 120 BPM / block origin beat 8: sample 37 must be ~8.00154167, not 8.

**Fix in wrapper, not Loom.** Author `process` sees a context whose
`transport` describes **this segment**, not the host block.

### API (`aura-core`)

Add to `ProcessContext` (already `#[non_exhaustive]`):

```rust
/// Host-block sample origin of this segment (`0` for an unsplit block).
pub block_offset: u32,
```

`ProcessContext::new` sets `block_offset = 0`. No extra builder.

Leave `Transport` as-is. No `steady_time` field.

### Wrapper (`aura-clap`)

1. Import `CLAP_EVENT_TRANSPORT`. Collect timed transports in
   `ProcessScratch`:

   ```rust
   transport_events: Vec<(u32, Transport)>, // reserved MAX_INPUT_EVENTS
   ```

2. `collect_input_events` maps `CLAP_EVENT_TRANSPORT` via existing
   `map_transport`. Push `(header.time, transport)`. Also use those times
   as split points (same as tuning events).

3. Per segment start `t0`:

   ```rust
   fn transport_at_segment(
       block: Option<Transport>,
       events: &[(u32, Transport)],
       t0: u32,
       sample_rate: f64,
   ) -> Option<Transport>
   ```

   Start from `block`. Apply every event with `time <= t0` (later wins).
   Advance remaining `t0 - last_event_or_0` samples:

   - seconds: `delta / sample_rate` when `position_seconds` is `Some`
   - beats: `delta / sample_rate * (tempo / 60.0)` when both
     `position_beats` and `tempo` are `Some`
   - missing tempo: do not invent beats

4. Assign `ctx.transport = transport_at_segment(...)` and
   `ctx.block_offset = t0 as u32` before `run_process_chunk`.

Seek/loop/tempo: a timed transport event **is** the new origin; do not
keep advancing past a loop jump from stale beat math.

VST3/LV2 segment transport is out of this branch.

### Tests (`crates/aura-clap/src/process_tests.rs`)

Probe plugin records `(block_offset, position_beats)` per chunk.

- `segment_transport_advances_with_splits`: 48 kHz, 128 frames, block
  transport beat 8 / 120 BPM, CHUNKED param splits at 37 and 91.
  Expects beats ≈ `8.0`, `8.00154167`, `8.00379167` and offsets `0/37/91`.
- `timed_transport_event_resets_segment_origin`: event at sample 64 with
  beat 16; segment starting at 64 reports 16, not 8+advance.

## G2 — Preserve `port_index` (blocks CLAP note acceptance)

**Bug:** `emit_note_events_at` hardcodes `port_index: -1` for
On/Off/Choke/End. Expressions already copy `ev.port_index`.
`NoteEvent::on/off` already init port 0. Loom cannot fix this.

### Fix

```rust
// crates/aura-clap/src/lib.rs  emit_note_events_at
port_index: ev.port_index,   // was -1
```

Keep overflow-recovery wildcards at `-1` (intentional all-notes choke).
Do not invent port validation beyond advertised single port id 0.

### Tests

- `emitted_note_on_keeps_author_port`: `notes_out` On with `port_index = 0`
  → host event port 0, not -1.
- `overflow_wildcard_choke_stays_unspecified`: recovery choke still -1.

Reuse `process_tests` host `out_events` collector.

## G3 — Silent param rescan (blocks Loom P09/P10 readback)

**Bug:** `request_param_rescan` is `pub(crate)`, only after state load.
`plugin_on_main_thread` only drains latency. `set_plain` updates the
shared value with no host cache invalidation. `EditorBridge::set_param`
is the **edit** path (PARAM_VALUE + gestures). Loom must not call raw
host functions.

### API

`ProcessContext`:

```rust
param_rescan_requested: bool, // new, default false; not public if a method exists

pub fn request_param_rescan(&mut self) {
    self.param_rescan_requested = true;
}
```

Audio-thread only. No PARAM_VALUE, no gestures.

`EditorBridge` (default no-op so other formats compile):

```rust
fn request_param_rescan(&self) {}
```

`ClapBridge::request_param_rescan`: set the same `AtomicBool` as process
uses, then `host_request_callback`. `plugin_on_main_thread` drains it
with existing `request_param_rescan(host)` (`CLAP_PARAM_RESCAN_VALUES`).
If already on the main thread, call rescan immediately.

Do **not** put this on `Params`.

### Instance

```rust
param_rescan_dirty: AtomicBool, // next to latency_dirty
```

After the process chunk loop, if any chunk set the flag:
`param_rescan_dirty.store(true)` + `host_request_callback`.
`plugin_on_main_thread` handles latency and rescan independently
(do not `return` after clearing latency).

### Tests

- Process path: plugin calls `ctx.request_param_rescan()`; host
  `request_callback` fires; `on_main_thread` increments rescan counter;
  `out_events` has no PARAM_VALUE / gesture.
- Editor path: `ClapBridge::request_param_rescan()` same host contract.
- Regression: state load still rescans (existing `state_tests.rs`).

## G4 — Lifecycle handoff (blocks Loom P09/P11 full banks)

**Bug:** `PluginLogic` has no author-visible start/stop/deactivate.
`plugin_stop_processing` is empty. `plugin_deactivate` drops DSP.
State hooks see params only. Load does not reset a live DSP counter.

Do **not** change `save_state_with_context` / `load_state_with_context`
signatures. Persist stays on `#[persist]` / params. Author copies live
registers into persist fields in `stop_processing`; restore in
`start_processing` / `apply_loaded_state`. Never wait for an audio ack
after stop.

### API (`PluginLogic`, empty defaults)

```rust
fn start_processing(_state: &mut Self::DspState, _params: &Self::Params) {}
fn stop_processing(_state: &mut Self::DspState, _params: &Self::Params) {}
fn deactivate(_state: &mut Self::DspState, _params: &Self::Params) {}
fn apply_loaded_state(_state: &mut Self::DspState, _params: &Self::Params) {}
```

### Wrapper

- `plugin_start_processing`: if `state` is `Some`, call `L::start_processing`; return true.
- `plugin_stop_processing`: if `state` is `Some`, call `L::stop_processing`. No process callback afterwards.
- `plugin_deactivate`: if `state` is `Some`, `L::deactivate` **then** `state = None`.
- After successful `load_state_with_context`, if `state` is `Some`, call
  `L::apply_loaded_state` (inactive load: params only, no DSP hook).

Inactive save/load stays callback-free. Suspended save sees whatever
`stop_processing` already wrote into persist/params.

### Tests (`state_tests.rs` + process)

Counter plugin: process increments; persist field mirrors on stop.

- Stop then save: blob has last count; no process after stop.
- Load while suspended: `apply_loaded_state` runs, counter matches blob;
  resume uses restored value.
- Load while inactive: params restore, DSP hook not called; activate/init
  as today.
- Deactivate calls `deactivate` before drop.

## G5 — Emit backpressure + equal-time Off-before-On

0.15.0 already: `set_limit`, overflow choke+CC120/123+ERROR, cached
`param_infos`. Still missing:

1. `emit_note_events_at` ignores `try_push`.
2. `NoteBuffer::try_push` inserts after equal-time events (On can precede Off).

### Fix

`emit_note_events_at` → `bool`. If any `try_push` is false: best-effort
wildcard choke (same as process overflow recovery), return false.
`plugin_process` treats that like `notes_out.overflowed()`: choke recovery
if not already done, `ProcessStatus::Error`. No retry queue across
blocks. No ack into `PluginLogic`.

`NoteBuffer` equal-time rank:

| kind | rank |
|------|------|
| Off / Choke / End | 0 |
| On | 1 |
| Expression / ParamMod / ParamValue | 2 |

Insert by `(sample_offset, rank)` so Off at t is before On at t.
Same-rank keeps existing order.

Do not change `MAX_NOTE_EVENTS` / `MAX_INPUT_EVENTS`. Do not advertise
a complete realtime guarantee.

### Tests

- `host_rejects_note_on_reports_error_and_choke` (count allocator: 0).
- `equal_offset_off_inserts_before_on` in `aura-core` note_events tests.

## Task order

1. G2 (one line + two tests).
2. G5 emit bool + equal-time rank.
3. G1 transport + `block_offset`.
4. G3 rescan flag / main-thread drain.
5. G4 lifecycle defaults + wrapper calls.

Commit per gap. Changelog only when code lands, under `[Unreleased]`.
No version bump on this branch.

## Non-goals

- Loom private wrapper / call-count offset
- VST3/LV2 segment transport
- DSP persistence inside the AURA blob without `#[persist]`
- Full RT proof, Off-retry after host rejection across blocks
- Bitwig / clap-validator (Loom acceptance after AURA release)
- Changing bank parameter 51
