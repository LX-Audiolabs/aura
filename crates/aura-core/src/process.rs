//! Per-block process context (minimal).

use aura_midi::{MidiBuffer, UmpBuffer};

use crate::config::ProcessMode;
use crate::note_events::NoteBuffer;
use crate::tuning::Tuning;

/// What the plugin wants after `process`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProcessStatus {
    /// Keep calling process (normal).
    #[default]
    Continue,
    /// Let the host determine further processing from the reported tail length.
    /// CLAP maps this to `CLAP_PROCESS_TAIL`, not sleep.
    TailFinished,
    /// Error — host may suspend.
    Error,
    /// No further processing needed until an event (note, parameter, transport)
    /// or a change in audio input. The host may suspend processing until then.
    /// Backends without sleep support treat this as [`Self::Continue`].
    Sleep,
}

/// Per-block context handed to `process()`.
///
/// Format wrappers fill [`Self::midi`] (7-bit) and [`Self::ump`] (native
/// packets). CLAP writes `CLAP_EVENT_MIDI2` into `ump` unchanged and still
/// mirrors a MIDI 1 image into `midi` when one exists. VST3/LV2 lift 7-bit
/// MIDI into type-0x2 UMP so a plugin can read one buffer.
///
/// CLAP also fills [`Self::notes`] with native note-on/off/choke, note
/// expressions, and per-note `PARAM_MOD` (`note_id >= 0`).
///
/// Plugin → host: [`Self::midi_out`] (7-bit), [`Self::ump_out`] (native UMP;
/// CLAP emits `CLAP_EVENT_MIDI2`), [`Self::notes_out`] (`NOTE_*` / `NOTE_END`).
/// VST3/LV2 down-convert `ump_out` and On/Off/Choke.
#[non_exhaustive]
pub struct ProcessContext {
    pub sample_rate: f64,
    pub block_size: usize,
    pub process_mode: ProcessMode,
    /// Host-block sample origin of this segment (`0` for an unsplit block).
    pub block_offset: u32,
    /// Host timeline for this block; `None` when the host provides none.
    pub transport: Option<crate::transport::Transport>,
    /// Host → plugin MIDI / note events for this block (sorted by sample offset).
    pub midi: MidiBuffer,
    /// Plugin → host MIDI / note events for this block (sorted by sample offset).
    pub midi_out: MidiBuffer,
    /// CLAP-shaped notes / expressions / poly mods (empty on VST3/LV2 today).
    pub notes: NoteBuffer,
    /// Plugin → host CLAP notes (`NOTE_ON`/`OFF`/`CHOKE`/`END` / expressions).
    pub notes_out: NoteBuffer,
    /// Host → plugin Universal MIDI Packets (MIDI 2 native + MIDI 1 as type 0x2).
    pub ump: UmpBuffer,
    /// Plugin → host UMP. CLAP emits `CLAP_EVENT_MIDI2`; VST3/LV2 down-convert.
    pub ump_out: UmpBuffer,
    /// Host-driven tuning context (CLAP `clap.tuning`).
    pub tuning: Tuning,
    /// Internal flag; prefer [`Self::request_param_rescan`]. Wrappers drain it after `process`.
    pub param_rescan_requested: bool,
}

impl ProcessContext {
    #[must_use]
    pub fn new(sample_rate: f64, block_size: usize) -> Self {
        Self {
            sample_rate,
            block_size,
            process_mode: ProcessMode::Realtime,
            block_offset: 0,
            transport: None,
            midi: MidiBuffer::new(),
            midi_out: MidiBuffer::new(),
            notes: NoteBuffer::new(),
            notes_out: NoteBuffer::new(),
            ump: UmpBuffer::new(),
            ump_out: UmpBuffer::new(),
            tuning: Tuning::disabled(),
            param_rescan_requested: false,
        }
    }

    /// Ask the host to invalidate cached parameter values without emitting
    /// automation or gestures. Audio-thread safe; wrappers deliver on main.
    pub fn request_param_rescan(&mut self) {
        self.param_rescan_requested = true;
    }

    #[must_use]
    pub fn with_process_mode(mut self, mode: ProcessMode) -> Self {
        self.process_mode = mode;
        self
    }

    #[must_use]
    pub fn with_transport(mut self, transport: crate::transport::Transport) -> Self {
        self.transport = Some(transport);
        self
    }

    #[must_use]
    pub fn with_midi(mut self, midi: MidiBuffer) -> Self {
        self.midi = midi;
        self
    }

    #[must_use]
    pub fn with_midi_out(mut self, midi_out: MidiBuffer) -> Self {
        self.midi_out = midi_out;
        self
    }

    #[must_use]
    pub fn with_notes(mut self, notes: NoteBuffer) -> Self {
        self.notes = notes;
        self
    }

    #[must_use]
    pub fn with_notes_out(mut self, notes_out: NoteBuffer) -> Self {
        self.notes_out = notes_out;
        self
    }

    #[must_use]
    pub fn with_ump(mut self, ump: UmpBuffer) -> Self {
        self.ump = ump;
        self
    }

    #[must_use]
    pub fn with_ump_out(mut self, ump_out: UmpBuffer) -> Self {
        self.ump_out = ump_out;
        self
    }

    #[must_use]
    pub fn with_tuning(mut self, tuning: Tuning) -> Self {
        self.tuning = tuning;
        self
    }

    /// Clear all event buffers so the context can be reused across blocks.
    pub fn clear_events(&mut self) {
        self.midi.clear();
        self.midi_out.clear();
        self.notes.clear();
        self.notes_out.clear();
        self.ump.clear();
        self.ump_out.clear();
    }
}

/// RAII guard that ORs Flush-To-Zero and Denormals-Are-Zero into MXCSR on
/// `x86_64` and restores the captured MXCSR on drop.
///
/// rustc documents changing the DAZ bit around ordinary Rust floating-point
/// as immediate UB (`core::arch::x86_64::_mm_setcsr`). AURA still enables
/// hardware FTZ+DAZ at the host callback edge so decaying IIR/reverb cannot
/// stall the audio thread — the same industry hole as JUCE
/// `ScopedNoDenormals`. The CSR write/restore live in `asm!`
/// (`stmxcsr`/`ldmxcsr`). [`crate::plugin::PluginLogic::process`] and format
/// glue stay ordinary Rust FP **outside** those blocks and are **not**
/// thereby defined.
///
/// Incoming rounding and exception-mask bits are preserved (`old | 0x8040`).
/// Drop restores the captured value, including on panic unwind inside
/// [`crate::host_fence::realtime_callback_with`]. Thread-bound (`!Send` /
/// `!Sync`). Non-`x86_64` is a no-op; the host/product owns that platform
/// denormal mode.
pub struct FtzDazGuard {
    #[cfg(target_arch = "x86_64")]
    old_csr: u32,
    thread: std::marker::PhantomData<*mut ()>,
}

impl FtzDazGuard {
    /// Capture MXCSR, OR FTZ/DAZ, return the guard.
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut old_csr = 0u32;
            let mut enabled = 0u32;
            // SAFETY: SSE/MXCSR exists on every x86_64 target. This block
            // only reads/writes MXCSR. It does not define later Rust FP
            // under the new DAZ mode.
            unsafe {
                core::arch::asm!(
                    "stmxcsr [{old}]",
                    "mov {tmp:e}, [{old}]",
                    "or {tmp:e}, 0x8040",
                    "mov [{enabled}], {tmp:e}",
                    "ldmxcsr [{enabled}]",
                    old = in(reg) &raw mut old_csr,
                    enabled = in(reg) &raw mut enabled,
                    tmp = out(reg) _,
                    options(nostack),
                );
            }
            let _ = enabled;
            Self {
                old_csr,
                thread: std::marker::PhantomData,
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            Self {
                thread: std::marker::PhantomData,
            }
        }
    }
}

impl Default for FtzDazGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FtzDazGuard {
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: Restore the captured MXCSR on the same thread. Does not
        // define Rust FP that ran between `new` and `drop`.
        unsafe {
            core::arch::asm!(
                "ldmxcsr [{old}]",
                old = in(reg) &raw const self.old_csr,
                options(nostack, preserves_flags),
            );
        }
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod ftz_tests {
    /// Hardware CSR sequence in one `asm!` block. Does not call
    /// [`super::FtzDazGuard`] — rustc still treats DAZ changes around
    /// ordinary Rust FP as UB, so tests must not observe MXCSR from Rust.
    #[test]
    fn csr_or_ftz_daz_and_restore_inside_one_asm_block() {
        let mut old = 0u32;
        let mut enabled = 0u32;
        let mut restored = 0u32;
        unsafe {
            core::arch::asm!(
                "stmxcsr [{old}]",
                "mov {tmp:e}, [{old}]",
                "and {tmp:e}, {clear}",
                "or {tmp:e}, 0x8040",
                "mov [{enabled}], {tmp:e}",
                "ldmxcsr [{enabled}]",
                "stmxcsr [{enabled}]",
                "ldmxcsr [{old}]",
                "stmxcsr [{restored}]",
                old = in(reg) &raw mut old,
                enabled = in(reg) &raw mut enabled,
                restored = in(reg) &raw mut restored,
                tmp = out(reg) _,
                clear = const !0x8040u32,
                options(nostack),
            );
        }
        assert_eq!(enabled & 0x8040, 0x8040);
        assert_eq!(enabled & !0x8040, old & !0x8040);
        assert_eq!(restored, old);
    }

    /// Empirical FTZ: tiny normals underflow to zero inside the same `asm!`
    /// block as set/restore. Not a compiler-contract proof for `process()`.
    #[test]
    fn hardware_ftz_flushes_underflow_product_inside_one_asm_block() {
        let x = 1.0e-20_f32;
        let mut old = 0u32;
        let mut enabled = 0u32;
        let product: f32;
        unsafe {
            core::arch::asm!(
                "stmxcsr [{old}]",
                "mov {tmp:e}, [{old}]",
                "or {tmp:e}, 0x8040",
                "mov [{enabled}], {tmp:e}",
                "ldmxcsr [{enabled}]",
                "mulss {x}, {x}",
                "ldmxcsr [{old}]",
                old = in(reg) &raw mut old,
                enabled = in(reg) &raw mut enabled,
                x = inout(xmm_reg) x => product,
                tmp = out(reg) _,
                options(nostack),
            );
        }
        let _ = enabled;
        assert_eq!(product, 0.0);
    }

    #[test]
    fn ieee_default_keeps_subnormal_times_two() {
        let x = f32::from_bits(1);
        assert_eq!((x * 2.0).to_bits(), 2);
    }
}
