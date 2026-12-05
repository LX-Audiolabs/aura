//! Minimal VST3 wrapper for AURA.
//!
//! **Spec:** [steinbergmedia/vst3sdk](https://github.com/steinbergmedia/vst3sdk)
//! is the source of truth. Bindings: [`vst3`](https://crates.io/crates/vst3)
//! (generated from the C++ headers; module layout mirrors the namespaces).
//!
//! ```ignore
//! aura_vst3::export_vst3!(MyPlugin);
//! ```
//!
//! Covers: `GetPluginFactory` entry, single-component model (`IComponent` +
//! `IAudioProcessor` + `IEditController` on one object), main FX bus
//! (mono/stereo from [`PluginLogic::bus_layouts`]), f32 samples, params
//! (1:1 `ParamID` map, no hash), state via
//! [`PluginLogic::save_state_with_context`] /
//! [`PluginLogic::load_state_with_context`] (`StateContext::Project`; default
//! AURA blob), parented GUI via `IPlugView` + the same [`Editor`] trait as
//! CLAP. MIDI note input (`PluginInfo::accepts_midi_in` declares the event
//! input bus). `setProcessing` maps to [`PluginLogic::start_processing`] /
//! [`stop_processing`](PluginLogic::stop_processing); `setActive(false)`
//! calls [`deactivate`](PluginLogic::deactivate) before dropping DSP.
//! `apply_loaded_state` is not invoked from `setState` (audio-thread race).

#![allow(clippy::missing_safety_doc)]
// ponytail: VST3 FFI glue — raw-pointer casts and C-int size conversions are
// spec-shaped; the "safer" spellings add noise without changing semantics.
// `unnecessary_cast`: the bindings alias enum types to `c_int`/`c_uint`
// depending on platform, so casts that are redundant on Windows keep the
// source portable. `non_snake_case`: trait method params mirror the C++ SDK.
#![allow(non_snake_case)]
#![allow(
    clippy::ptr_as_ptr,
    clippy::ref_as_ptr,
    clippy::borrow_as_ptr,
    clippy::cast_ptr_alignment,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::unnecessary_cast
)]

mod gui;

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, PoisonError};

use aura_core::info::PluginCategory;
use aura_core::transport::Transport;
use aura_core::{
    AudioBuffer, AudioConfig, BusLayout, MidiBuffer, MidiMessage, MidiStatus, NoteBuffer,
    PluginLogic, ProcessContext, ProcessMode, StateContext, UmpBuffer, append_midi_as_ump,
    append_notes_as_midi, append_ump_as_midi, host_callback_with, layout_at,
};
use aura_params::{ParamFlags, ParamInfo, ParamValueKind, Params};
use gui::GuiState;
use vst3::Steinberg::Vst::BusDirections_::{kInput, kOutput};
use vst3::Steinberg::Vst::BusInfo_::BusFlags_::kDefaultActive;
use vst3::Steinberg::Vst::BusTypes_::{kAux, kMain};
use vst3::Steinberg::Vst::Event_::EventTypes_;
use vst3::Steinberg::Vst::MediaTypes_::{kAudio, kEvent};
use vst3::Steinberg::Vst::ParameterInfo_::ParameterFlags_::{
    kCanAutomate, kIsBypass, kIsHidden, kIsList, kIsReadOnly,
};
use vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_::{
    kBarPositionValid, kCycleActive, kCycleValid, kPlaying, kProjectTimeMusicValid, kRecording,
    kTempoValid, kTimeSigValid,
};
use vst3::Steinberg::Vst::ProcessModes_::{kOffline, kPrefetch};
use vst3::Steinberg::Vst::SymbolicSampleSizes_::kSample32;
use vst3::Steinberg::Vst::{
    BusDirection, BusInfo, BusType, Event, IAudioProcessor, IAudioProcessor_iid,
    IAudioProcessorTrait, IComponent, IComponent_iid, IComponentHandler, IComponentTrait,
    IEditController, IEditController_iid, IEditControllerTrait, IEventList, IEventListTrait,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, IoMode, MediaType,
    NoteOffEvent, NoteOnEvent, ParamID, ParamValue, ParameterInfo, ProcessData, ProcessSetup,
    RoutingInfo, SpeakerArrangement, String128, TChar, kRootUnitId,
};
// IPlugView / TBool live in Steinberg root, not Steinberg::Vst.
use vst3::Steinberg::{
    FIDString, FUnknown, IBStream, IBStreamTrait, IPlugView, IPluginBaseTrait, IPluginFactory,
    IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2,
    PFactoryInfo, TBool, TUID, char8, int32, kInternalError, kInvalidArgument, kNoInterface,
    kNotImplemented, kResultFalse, kResultOk, tresult, uint32,
};
use vst3::{Class, ComPtr, ComRef, ComWrapper};

// ---------------------------------------------------------------------------
// Export macro
// ---------------------------------------------------------------------------

/// Hidden re-export so [`export_vst3!`] can name vst3 types without a
/// direct plugin dependency on the `vst3` crate.
#[doc(hidden)]
pub use vst3 as __vst3;

/// Export `$logic` ([`PluginLogic`]) as this cdylib's VST3 entry point.
///
/// Emits `GetPluginFactory` plus the platform module init/exit stubs hosts
/// look for (`InitDll`/`ExitDll` on Windows, `BundleEntry`/`BundleExit` on
/// macOS, `ModuleEntry`/`ModuleExit` on Linux).
#[macro_export]
macro_rules! export_vst3 {
    ($logic:ty) => {
        /// VST3 module entry point called by the host after loading the bundle.
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn GetPluginFactory() -> *mut $crate::__vst3::Steinberg::IPluginFactory
        {
            $crate::plugin_factory::<$logic>()
        }

        #[cfg(target_os = "windows")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn InitDll() -> bool {
            true
        }

        #[cfg(target_os = "windows")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn ExitDll() -> bool {
            true
        }

        #[cfg(target_os = "macos")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn BundleEntry(_bundle_ref: *mut core::ffi::c_void) -> bool {
            true
        }

        #[cfg(target_os = "macos")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn BundleExit() -> bool {
            true
        }

        #[cfg(target_os = "linux")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn ModuleEntry(_library_handle: *mut core::ffi::c_void) -> bool {
            true
        }

        #[cfg(target_os = "linux")]
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub extern "system" fn ModuleExit() -> bool {
            true
        }
    };
}

/// Create a fresh plugin factory for `L`. Hosts call this once via
/// `GetPluginFactory` and own the returned reference.
#[must_use]
pub fn plugin_factory<L: PluginLogic>() -> *mut IPluginFactory {
    let wrapper = ComWrapper::new(Factory::<L>(PhantomData));
    match wrapper.to_com_ptr::<IPluginFactory>() {
        Some(ptr) => ComPtr::into_raw(ptr),
        None => ptr::null_mut(),
    }
}

// ---------------------------------------------------------------------------
// Class ID (TUID)
// ---------------------------------------------------------------------------

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a 64-bit over `bytes` with a custom offset seed.
const fn fnv1a(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash
}

/// Deterministic 16-byte class ID derived from an ID string: two FNV-1a
/// 64-bit passes with different offset seeds, little-endian packed.
///
/// **Changing the ID string breaks host compatibility** — saved sessions and
/// automation resolve the plugin by this ID, so `PluginInfo::vst3_id` is
/// forever once shipped.
#[must_use]
pub fn tuid_bytes(id: &str) -> [u8; 16] {
    let a = fnv1a(FNV_OFFSET, id.as_bytes());
    // Second pass: offset basis with rotated halves, so the two 64-bit
    // lanes are independent functions of the input.
    let b = fnv1a(
        FNV_OFFSET.rotate_left(32) ^ 0x9e37_79b9_7f4a_7c15,
        id.as_bytes(),
    );
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&a.to_le_bytes());
    out[8..].copy_from_slice(&b.to_le_bytes());
    out
}

/// Class TUID for `L`, derived from `vst3_id` (fallback `clap_id`).
/// OpenGL builds (`backend-gl`) hash the `-gl`-suffixed id so both variants
/// get distinct CIDs. Cached per monomorphization.
fn class_id<L: PluginLogic>() -> TUID {
    static CELL: OnceLock<TUID> = OnceLock::new();
    *CELL.get_or_init(|| {
        let id = L::info().vst3_id_for(cfg!(feature = "backend-gl"));
        tuid_bytes(&id).map(|b| b as c_char)
    })
}

// ---------------------------------------------------------------------------
// String helpers (char8 = ASCII-ish, String128 = UTF-16)
// ---------------------------------------------------------------------------

/// Copy `s` into a fixed `char8` field, NUL-padded, truncated to fit.
fn write_char8(dst: &mut [char8], s: &str) {
    dst.fill(0);
    let n = s.len().min(dst.len().saturating_sub(1));
    for (d, b) in dst.iter_mut().zip(s.as_bytes()).take(n) {
        *d = *b as char8;
    }
}

/// Copy `s` into a `String128` as UTF-16, NUL-padded, truncated to 127 units.
fn write_string128(dst: &mut String128, s: &str) {
    dst.fill(0);
    for (d, u) in dst.iter_mut().zip(s.encode_utf16().take(127)) {
        *d = u;
    }
}

/// Read a NUL-terminated host UTF-16 string (bounded).
unsafe fn read_tchar(ptr: *const TChar) -> String {
    const MAX: usize = 4096;
    let mut units = Vec::new();
    for i in 0..MAX {
        // SAFETY: caller guarantees a valid NUL-terminated string; the bound
        // caps damage from a misbehaving host.
        let u = unsafe { *ptr.add(i) };
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

// ---------------------------------------------------------------------------
// Factory
// ---------------------------------------------------------------------------

struct Factory<L: PluginLogic>(PhantomData<fn() -> L>);

impl<L: PluginLogic> Class for Factory<L> {
    type Interfaces = (IPluginFactory, IPluginFactory2);
}

impl<L: PluginLogic> IPluginFactoryTrait for Factory<L> {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        if info.is_null() {
            return kInvalidArgument;
        }
        let meta = L::info();
        // SAFETY: non-null, host-owned out struct per spec.
        let info = unsafe { &mut *info };
        write_char8(&mut info.vendor, meta.vendor);
        write_char8(&mut info.url, meta.url);
        write_char8(&mut info.email, "");
        info.flags = vst3::Steinberg::PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> int32 {
        1
    }

    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        if index != 0 || info.is_null() {
            return kInvalidArgument;
        }
        let meta = L::info();
        // SAFETY: non-null, host-owned out struct per spec.
        let info = unsafe { &mut *info };
        info.cid = class_id::<L>();
        info.cardinality = vst3::Steinberg::PClassInfo_::ClassCardinality_::kManyInstances as int32;
        write_char8(&mut info.category, "Audio Module Class");
        write_char8(&mut info.name, meta.name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: non-null out pointer per spec.
        unsafe { *obj = ptr::null_mut() };
        // SAFETY: FIDString here carries a 16-byte TUID per spec.
        let cid = unsafe { &*(cid as *const TUID) };
        if *cid != class_id::<L>() {
            return kInvalidArgument;
        }
        // SAFETY: same as above.
        let iid = unsafe { &*(iid as *const TUID) };

        // Single-component model: the same object serves IComponent and
        // IEditController. Fresh instance per call.
        let wrapper = ComWrapper::new(Component::<L>::new());
        let ptr: *mut c_void = if *iid == IComponent_iid {
            wrapper
                .to_com_ptr::<IComponent>()
                .map_or(ptr::null_mut(), |p| ComPtr::into_raw(p).cast())
        } else if *iid == IEditController_iid {
            wrapper
                .to_com_ptr::<IEditController>()
                .map_or(ptr::null_mut(), |p| ComPtr::into_raw(p).cast())
        } else if *iid == IAudioProcessor_iid {
            wrapper
                .to_com_ptr::<IAudioProcessor>()
                .map_or(ptr::null_mut(), |p| ComPtr::into_raw(p).cast())
        } else {
            return kNoInterface;
        };
        // SAFETY: non-null out pointer per spec.
        unsafe { *obj = ptr };
        kResultOk
    }
}

impl<L: PluginLogic> IPluginFactory2Trait for Factory<L> {
    unsafe fn getClassInfo2(&self, index: int32, info: *mut PClassInfo2) -> tresult {
        if index != 0 || info.is_null() {
            return kInvalidArgument;
        }
        let meta = L::info();
        // SAFETY: non-null, host-owned out struct per spec.
        let info = unsafe { &mut *info };
        info.cid = class_id::<L>();
        info.cardinality = vst3::Steinberg::PClassInfo_::ClassCardinality_::kManyInstances as int32;
        write_char8(&mut info.category, "Audio Module Class");
        write_char8(&mut info.name, meta.name);
        info.classFlags = 0;
        write_char8(
            &mut info.subCategories,
            match meta.category {
                PluginCategory::Effect => "Fx",
                PluginCategory::Analyzer => "Fx|Analyzer",
                PluginCategory::Instrument => "Instrument",
                PluginCategory::NoteEffect => "Fx|Note Expression",
            },
        );
        write_char8(&mut info.vendor, meta.vendor);
        write_char8(&mut info.version, meta.version);
        write_char8(&mut info.sdkVersion, "VST 3.7");
        kResultOk
    }
}

// ---------------------------------------------------------------------------
// Component (IComponent + IAudioProcessor + IEditController, single object)
// ---------------------------------------------------------------------------

/// Exclusive runtime ownership. The audio thread attempts ownership once;
/// lifecycle methods also reject overlapping calls. Unlock is a release store,
/// never a kernel wakeup (unlike a contended OS mutex).
struct Runtime<T> {
    owned: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: only the successful acquire-CAS owner can access value. Release in
// RuntimeGuard::drop publishes all writes before another owner accesses it.
// Moving ownership between threads requires T: Send, not T: Sync.
unsafe impl<T: Send> Sync for Runtime<T> {}

impl<T> Runtime<T> {
    fn new(value: T) -> Self {
        Self {
            owned: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }
    fn try_lock(&self) -> Option<RuntimeGuard<'_, T>> {
        self.owned
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| RuntimeGuard(self, PhantomData))
    }
}
struct RuntimeGuard<'a, T>(&'a Runtime<T>, PhantomData<&'a mut T>);
impl<T> Deref for RuntimeGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this guard exclusively owns the runtime until drop.
        unsafe { &*self.0.value.get() }
    }
}
impl<T> DerefMut for RuntimeGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this guard exclusively owns the runtime until drop.
        unsafe { &mut *self.0.value.get() }
    }
}
impl<T> Drop for RuntimeGuard<'_, T> {
    fn drop(&mut self) {
        self.0.owned.store(false, Ordering::Release);
    }
}

struct Component<L: PluginLogic> {
    params: Arc<L::Params>,
    /// Shared with `IPlugView` (editor open/close, bridge, sample rate).
    gui: Arc<GuiState>,
    inner: Runtime<Inner<L>>,
    layouts: Vec<BusLayout>,
    layout_index: AtomicUsize,
    accepts_midi: bool,
    emits_midi: bool,
    latency: AtomicU32,
    tail: AtomicU32,
}

struct Inner<L: PluginLogic> {
    state: Option<L::DspState>,
    sample_rate: f64,
    max_samples: usize,
    process_mode: ProcessMode,
    active: bool,
    processing: bool,
    /// Index into `L::bus_layouts()` last accepted by `setBusArrangements`.
    layout_index: usize,
    scratch: ProcessScratch,
}

/// Audio-thread working set. Reserved in `setupProcessing` / `setActive`.
struct ProcessScratch {
    midi: MidiBuffer,
    midi_out: MidiBuffer,
    notes_out: NoteBuffer,
    ump: UmpBuffer,
    ump_out: UmpBuffer,
    silence: Vec<f32>,
}

const MAX_AUDIO_CH: usize = 8;
const MAX_MIDI_EVENTS: usize = 4096;

impl ProcessScratch {
    fn new() -> Self {
        Self {
            midi: MidiBuffer::new(),
            midi_out: MidiBuffer::new(),
            notes_out: NoteBuffer::new(),
            ump: UmpBuffer::new(),
            ump_out: UmpBuffer::new(),
            silence: Vec::new(),
        }
    }

    fn prepare(&mut self, max_frames: usize) {
        self.midi.set_limit(MAX_MIDI_EVENTS);
        self.midi_out.set_limit(MAX_MIDI_EVENTS);
        self.notes_out.set_limit(MAX_MIDI_EVENTS);
        self.ump.set_limit(MAX_MIDI_EVENTS);
        self.ump_out.set_limit(MAX_MIDI_EVENTS);
        if self.silence.len() < max_frames {
            self.silence.resize(max_frames, 0.0);
        }
    }
}

fn accept_midi_event(len: usize, essential: bool) -> bool {
    essential || len < MAX_MIDI_EVENTS
}

impl<L: PluginLogic> Component<L> {
    fn new() -> Self {
        let params = Arc::new(L::Params::default());
        let gui = GuiState::new(Arc::clone(&params) as Arc<dyn Params>);
        Self {
            params,
            gui,
            layouts: L::bus_layouts(),
            layout_index: AtomicUsize::new(0),
            accepts_midi: L::info().accepts_midi_in,
            emits_midi: L::info().emits_midi,
            latency: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            inner: Runtime::new(Inner {
                state: None,
                sample_rate: 44_100.0,
                max_samples: 0,
                process_mode: ProcessMode::Realtime,
                active: false,
                processing: false,
                layout_index: 0,
                scratch: ProcessScratch::new(),
            }),
        }
    }

    fn selected_layout(&self) -> BusLayout {
        layout_at(&self.layouts, self.layout_index.load(Ordering::Relaxed))
    }

    /// Max main-bus channel count across all declared layouts (`BusInfo` report).
    fn max_main_channels(&self, is_input: bool) -> i32 {
        let layouts = &self.layouts;
        let n = layouts
            .iter()
            .map(|l| {
                if is_input {
                    l.main_input_channels()
                } else {
                    l.main_output_channels()
                }
            })
            .max()
            .unwrap_or(2);
        n as i32
    }

    /// Max sidechain-bus channel count across all declared layouts.
    fn max_sidechain_channels(&self) -> i32 {
        let layouts = &self.layouts;
        let n = layouts
            .iter()
            .map(|l| l.sidechain_input_channels())
            .max()
            .unwrap_or(0);
        n as i32
    }

    /// Max aux-out bus channel count across all declared layouts.
    fn max_aux_channels(&self) -> i32 {
        let layouts = &self.layouts;
        let n = layouts
            .iter()
            .map(|l| l.aux_output_channels())
            .max()
            .unwrap_or(0);
        n as i32
    }

    fn find_info(&self, id: u32) -> Option<ParamInfo> {
        self.params.param_infos().into_iter().find(|p| p.id == id)
    }

    unsafe fn apply_param_changes(&self, changes: *mut IParameterChanges) {
        // SAFETY: host guarantees `changes` is valid for this process call.
        let Some(changes) = (unsafe { ComRef::from_raw(changes) }) else {
            return;
        };
        let count = unsafe { changes.getParameterCount() };
        for i in 0..count {
            let queue = unsafe { changes.getParameterData(i) };
            // SAFETY: queue pointers from the host are valid for this call.
            let Some(queue) = (unsafe { ComRef::from_raw(queue) }) else {
                continue;
            };
            let id = unsafe { queue.getParameterId() };
            let points = unsafe { queue.getPointCount() };
            if points <= 0 {
                continue;
            }
            let mut sample_offset: int32 = 0;
            let mut value: ParamValue = 0.0;
            // Block-accurate application: the last point in the queue wins.
            let ok = unsafe { queue.getPoint(points - 1, &mut sample_offset, &mut value) };
            if ok == kResultOk {
                self.params.set_normalized(id, value);
            }
        }
    }

    // Host buffer glue + bus layout + MIDI — length is inherent to VST3 process.
    #[allow(clippy::too_many_lines)]
    unsafe fn process_audio(&self, data: *mut ProcessData) -> tresult {
        // Author `process` must not unwind across the COM ABI.
        aura_core::host_fence::realtime_callback_with(kInternalError, || {
            let _denormals = aura_core::process::FtzDazGuard::new();
            if data.is_null() {
                return kInvalidArgument;
            }
            // SAFETY: non-null; valid for the duration of the process call.
            let data = unsafe { &*data };
            let frames = data.numSamples.max(0) as usize;

            if !data.inputParameterChanges.is_null() {
                unsafe { self.apply_param_changes(data.inputParameterChanges) };
            }

            let transport = if data.processContext.is_null() {
                None
            } else {
                // SAFETY: non-null; valid for the duration of the process call.
                Some(map_transport(unsafe { &*data.processContext }))
            };

            if frames == 0 {
                return kResultOk;
            }

            let Some(mut inner) = self.inner.try_lock() else {
                unsafe { silence_outputs(data) };
                return kResultFalse;
            };
            if !inner.active || !inner.processing {
                return kResultOk;
            }
            if data.symbolicSampleSize != kSample32 as int32 {
                return kResultFalse;
            }
            let sample_rate = inner.sample_rate;
            let process_mode = inner.process_mode;
            let layout = layout_at(&self.layouts, inner.layout_index);
            let main_in_ch = layout.main_input_channels() as usize;
            let sidechain_in_ch = layout.sidechain_input_channels() as usize;
            let main_out_ch = layout.main_output_channels() as usize;
            let total_in_ch = main_in_ch + sidechain_in_ch;
            let mut out_ch = layout.total_output_channels() as usize;
            let max_samples = inner.max_samples;
            if out_ch > MAX_AUDIO_CH || total_in_ch > MAX_AUDIO_CH {
                return kResultOk;
            }
            if max_samples == 0 || frames > max_samples {
                return kResultFalse;
            }
            if inner.scratch.silence.len() < frames {
                return kResultFalse;
            }
            if inner.state.is_none() {
                return kResultOk;
            }
            if data.numOutputs <= 0 || data.outputs.is_null() {
                return kResultOk;
            }

            let mut in_ptrs = [ptr::null::<f32>(); MAX_AUDIO_CH];
            let mut filled_in = 0usize;
            if data.numInputs > 0 && !data.inputs.is_null() {
                for bus_i in 0..data.numInputs as usize {
                    if filled_in >= total_in_ch {
                        break;
                    }
                    let bus = unsafe { &*data.inputs.add(bus_i) };
                    let ptrs = unsafe { bus.__field0.channelBuffers32 };
                    if ptrs.is_null() {
                        continue;
                    }
                    for c in 0..bus.numChannels.max(0) as usize {
                        if filled_in >= total_in_ch {
                            break;
                        }
                        in_ptrs[filled_in] = unsafe { *ptrs.add(c) };
                        filled_in += 1;
                    }
                }
            }

            let mut out_ptrs = [ptr::null_mut::<f32>(); MAX_AUDIO_CH];
            let mut filled_out = 0usize;
            for bus_i in 0..data.numOutputs as usize {
                if filled_out >= out_ch {
                    break;
                }
                let bus = unsafe { &*data.outputs.add(bus_i) };
                let ptrs = unsafe { bus.__field0.channelBuffers32 };
                if ptrs.is_null() {
                    continue;
                }
                for c in 0..bus.numChannels.max(0) as usize {
                    if filled_out >= out_ch {
                        break;
                    }
                    out_ptrs[filled_out] = unsafe { *ptrs.add(c) };
                    filled_out += 1;
                }
            }
            if filled_out == 0 || out_ptrs[..filled_out].iter().any(|p| p.is_null()) {
                return kResultOk;
            }
            out_ch = filled_out;
            let main_out_for_buf = main_out_ch.min(out_ch);

            inner.scratch.midi.clear();
            inner.scratch.midi_out.clear();
            inner.scratch.notes_out.clear();
            inner.scratch.ump.clear();
            inner.scratch.ump_out.clear();
            if self.accepts_midi && !data.inputEvents.is_null() {
                unsafe { collect_input_events(data.inputEvents, &mut inner.scratch.midi) };
            }
            {
                let scratch = &mut inner.scratch;
                append_midi_as_ump(&mut scratch.ump, &scratch.midi);
            }
            let input_overflow = inner.scratch.midi.overflowed() || inner.scratch.ump.overflowed();
            if input_overflow {
                let scratch = &mut inner.scratch;
                fill_note_offs(&mut scratch.midi);
                scratch.ump.clear();
                append_midi_as_ump(&mut scratch.ump, &scratch.midi);
            }
            let midi = std::mem::take(&mut inner.scratch.midi);
            let midi_out = std::mem::take(&mut inner.scratch.midi_out);
            let notes_out = std::mem::take(&mut inner.scratch.notes_out);
            let ump = std::mem::take(&mut inner.scratch.ump);
            let ump_out = std::mem::take(&mut inner.scratch.ump_out);

            let mut ctx = {
                // Distinct fields; raw slice so we can also mut-borrow `state`.
                let silence =
                    unsafe { std::slice::from_raw_parts(inner.scratch.silence.as_ptr(), frames) };
                let mut in_store = [&[] as &[f32]; MAX_AUDIO_CH];
                for i in 0..total_in_ch {
                    in_store[i] = if in_ptrs[i].is_null() {
                        silence
                    } else {
                        unsafe { std::slice::from_raw_parts(in_ptrs[i], frames) }
                    };
                }
                let in_refs = &in_store[..total_in_ch];
                let state = inner.state.as_mut().expect("checked is_none above");
                let mut ctx = ProcessContext::new(sample_rate, frames)
                    .with_process_mode(process_mode)
                    .with_midi(midi)
                    .with_midi_out(midi_out)
                    .with_notes_out(notes_out)
                    .with_ump(ump)
                    .with_ump_out(ump_out);
                ctx.transport = transport;
                let _ = unsafe {
                    run_process_chunk::<L>(
                        state,
                        &self.params,
                        in_refs,
                        out_ptrs,
                        out_ch,
                        main_out_for_buf,
                        0,
                        frames,
                        main_in_ch,
                        sidechain_in_ch,
                        &mut ctx,
                    )
                };
                ctx
            };
            inner.scratch.midi = std::mem::take(&mut ctx.midi);
            if self.emits_midi && !data.outputEvents.is_null() {
                append_ump_as_midi(&mut ctx.midi_out, &ctx.ump_out);
                append_notes_as_midi(&mut ctx.midi_out, &ctx.notes_out);
                if !input_overflow
                    && !ctx.midi_out.is_empty()
                    && !ctx.midi_out.overflowed()
                    && !ctx.notes_out.overflowed()
                    && !ctx.ump_out.overflowed()
                {
                    unsafe { emit_output_events(data.outputEvents, &ctx.midi_out) };
                }
            }
            let overflowed = input_overflow
                || ctx.midi_out.overflowed()
                || ctx.notes_out.overflowed()
                || ctx.ump_out.overflowed();
            inner.scratch.midi_out = std::mem::take(&mut ctx.midi_out);
            inner.scratch.midi_out.clear();
            inner.scratch.notes_out = std::mem::take(&mut ctx.notes_out);
            inner.scratch.notes_out.clear();
            inner.scratch.ump = std::mem::take(&mut ctx.ump);
            inner.scratch.ump_out = std::mem::take(&mut ctx.ump_out);
            inner.scratch.ump_out.clear();
            if let Some(state) = inner.state.as_ref() {
                self.latency.store(L::latency(state), Ordering::Relaxed);
                self.tail.store(L::tail_length(state), Ordering::Relaxed);
            }
            if overflowed {
                unsafe {
                    silence_outputs(data);
                    recover_output_events(data.outputEvents, &mut inner.scratch.midi_out);
                };
                return kResultFalse;
            }
            kResultOk
        })
    }
}

impl<L: PluginLogic> Class for Component<L> {
    type Interfaces = (IComponent, IAudioProcessor, IEditController);
}

impl<L: PluginLogic> IPluginBaseTrait for Component<L> {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        // Main-thread GUI factory — same timing as CLAP `plugin_init`.
        let editor = L::editor(Arc::clone(&self.params));
        *self
            .gui
            .editor
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = editor;
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        if let Some(editor) = self
            .gui
            .editor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            editor.close();
        }
        *self
            .gui
            .editor
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .gui
            .handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .gui
            .frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        kResultOk
    }
}

impl<L: PluginLogic> IComponentTrait for Component<L> {
    unsafe fn getControllerClassId(&self, classId: *mut TUID) -> tresult {
        if classId.is_null() {
            return kInvalidArgument;
        }
        // Single component: controller CID == component CID.
        // SAFETY: non-null, host provides 16 writable bytes per spec.
        unsafe { *classId = class_id::<L>() };
        kResultOk
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        // kSimple / kAdvanced / kOfflineProcessing all accepted, no behavior change.
        kResultOk
    }

    unsafe fn getBusCount(&self, r#type: MediaType, dir: BusDirection) -> int32 {
        if r#type == kEvent as MediaType {
            let info = L::info();
            if dir == kInput as BusDirection {
                return int32::from(info.accepts_midi_in);
            }
            return int32::from(info.emits_midi);
        }
        if r#type != kAudio as MediaType {
            return 0;
        }
        // Port counts (not channels): main ± sidechain in / main ± aux out.
        if dir == kInput as BusDirection {
            let has_in = self.layouts.iter().any(|l| l.main_in.is_some());
            let has_sc = self.layouts.iter().any(|l| l.sidechain_in.is_some());
            i32::from(has_in) + i32::from(has_sc)
        } else {
            let has_aux = self.layouts.iter().any(|l| l.aux_out.is_some());
            1 + i32::from(has_aux)
        }
    }

    unsafe fn getBusInfo(
        &self,
        r#type: MediaType,
        dir: BusDirection,
        index: int32,
        bus: *mut BusInfo,
    ) -> tresult {
        if bus.is_null() {
            return kInvalidArgument;
        }
        if r#type == kEvent as MediaType {
            let info = L::info();
            let valid = if dir == kInput as BusDirection {
                info.accepts_midi_in
            } else {
                info.emits_midi
            };
            if !valid || index != 0 {
                return kInvalidArgument;
            }
            // SAFETY: non-null, host-owned out struct per spec.
            let bus = unsafe { &mut *bus };
            bus.mediaType = kEvent as MediaType;
            bus.direction = dir;
            bus.channelCount = 1;
            write_string128(
                &mut bus.name,
                if dir == kInput as BusDirection {
                    "MIDI In"
                } else {
                    "MIDI Out"
                },
            );
            bus.busType = kMain as BusType;
            bus.flags = kDefaultActive as uint32;
            return kResultOk;
        }
        if r#type != kAudio as MediaType
            || (dir != kInput as BusDirection && dir != kOutput as BusDirection)
        {
            return kInvalidArgument;
        }
        if dir == kInput as BusDirection && index < 0 {
            return kInvalidArgument;
        }

        let is_input = dir == kInput as BusDirection;
        let (channels, name, bus_type) = if is_input {
            match index {
                0 if self.max_main_channels(true) > 0 => {
                    (self.max_main_channels(true), "Input", kMain)
                }
                1 if self.max_sidechain_channels() > 0 => {
                    (self.max_sidechain_channels(), "Sidechain", kAux)
                }
                _ => return kInvalidArgument,
            }
        } else {
            match index {
                0 => (self.max_main_channels(false), "Output", kMain),
                1 if self.max_aux_channels() > 0 => (self.max_aux_channels(), "Aux", kAux),
                _ => return kInvalidArgument,
            }
        };

        // SAFETY: non-null, host-owned out struct per spec.
        let bus = unsafe { &mut *bus };
        bus.mediaType = kAudio as MediaType;
        bus.direction = dir;
        bus.channelCount = channels as int32;
        write_string128(&mut bus.name, name);
        bus.busType = bus_type as BusType;
        bus.flags = kDefaultActive as uint32;
        kResultOk
    }

    unsafe fn getRoutingInfo(
        &self,
        _inInfo: *mut RoutingInfo,
        _outInfo: *mut RoutingInfo,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(
        &self,
        _type: MediaType,
        _dir: BusDirection,
        _index: int32,
        _state: TBool,
    ) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        let Some(mut inner) = self.inner.try_lock() else {
            return kResultFalse;
        };
        if state != 0 {
            if inner.active {
                return kResultOk;
            }
            let layout = layout_at(&self.layouts, inner.layout_index);
            let config = AudioConfig::new(inner.sample_rate, inner.max_samples)
                .with_process_mode(inner.process_mode)
                .with_channels(layout.main_input_channels(), layout.main_output_channels())
                .with_sidechain_channels(layout.sidechain_input_channels())
                .with_aux_channels(layout.aux_output_channels());
            let mut dsp = L::init(&self.params, inner.sample_rate);
            self.params.set_sample_rate(inner.sample_rate);
            L::reset(&mut dsp, &self.params, &config);
            let scratch_frames = inner.max_samples.max(8192);
            inner.scratch.prepare(scratch_frames);
            self.latency.store(L::latency(&dsp), Ordering::Relaxed);
            self.tail.store(L::tail_length(&dsp), Ordering::Relaxed);
            inner.state = Some(dsp);
            inner.active = true;
        } else {
            if let Some(dsp) = inner.state.as_mut() {
                L::deactivate(dsp, &self.params);
            }
            inner.active = false;
            inner.processing = false;
            inner.state = None;
            self.latency.store(0, Ordering::Relaxed);
            self.tail.store(0, Ordering::Relaxed);
        }
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        load_state::<L>(&self.params, state)
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        save_state::<L>(&self.params, state)
    }
}

impl<L: PluginLogic> IAudioProcessorTrait for Component<L> {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        numIns: int32,
        outputs: *mut SpeakerArrangement,
        numOuts: int32,
    ) -> tresult {
        if numOuts < 1 || outputs.is_null() {
            return kResultFalse;
        }
        // SAFETY: host arrays sized by numIns/numOuts.
        let out_ch = speaker_channel_count(unsafe { *outputs });
        let aux_ch = if numOuts >= 2 {
            speaker_channel_count(unsafe { *outputs.add(1) })
        } else {
            0
        };
        if numIns < 0 || inputs.is_null() && numIns > 0 {
            return kResultFalse;
        }
        let in_ch = if numIns == 0 {
            0
        } else {
            speaker_channel_count(unsafe { *inputs })
        };
        let sidechain_ch = if numIns >= 2 {
            speaker_channel_count(unsafe { *inputs.add(1) })
        } else {
            0
        };

        let layouts = &self.layouts;
        let Some(idx) = layouts.iter().position(|l| {
            l.main_input_channels() == in_ch
                && l.sidechain_input_channels() == sidechain_ch
                && l.main_output_channels() == out_ch
                && l.aux_output_channels() == aux_ch
        }) else {
            return kResultFalse;
        };
        let Some(mut inner) = self.inner.try_lock() else {
            return kResultFalse;
        };
        if inner.active {
            return kResultFalse;
        }
        inner.layout_index = idx;
        self.layout_index.store(idx, Ordering::Relaxed);
        kResultOk
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: int32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if arr.is_null() {
            return kInvalidArgument;
        }
        let layout = self.selected_layout();
        let is_input = dir == kInput as BusDirection;
        let channels = if is_input {
            match index {
                0 => layout.main_input_channels(),
                1 => layout.sidechain_input_channels(),
                _ => return kInvalidArgument,
            }
        } else {
            match index {
                0 => layout.main_output_channels(),
                1 => layout.aux_output_channels(),
                _ => return kInvalidArgument,
            }
        };
        let Some(sa) = arrangement_for_channels(channels) else {
            return kInvalidArgument;
        };
        // SAFETY: non-null, host-owned out value per spec.
        unsafe { *arr = sa };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, symbolicSampleSize: int32) -> tresult {
        if symbolicSampleSize == kSample32 as int32 {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> uint32 {
        self.latency.load(Ordering::Relaxed)
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        if setup.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: non-null, host-owned struct per spec.
        let setup = unsafe { &*setup };
        if setup.symbolicSampleSize != kSample32 as int32 {
            return kResultFalse;
        }
        {
            let Some(mut inner) = self.inner.try_lock() else {
                return kResultFalse;
            };
            inner.sample_rate = setup.sampleRate;
            inner.max_samples = setup.maxSamplesPerBlock.max(0) as usize;
            inner.process_mode = map_process_mode(setup.processMode);
            let scratch_frames = inner.max_samples.max(8192);
            inner.scratch.prepare(scratch_frames);
        }
        self.params.set_sample_rate(setup.sampleRate);
        self.gui.set_sample_rate(setup.sampleRate);
        kResultOk
    }

    unsafe fn setProcessing(&self, state: TBool) -> tresult {
        aura_core::host_fence::realtime_callback_with(kInternalError, || {
            let Some(mut inner) = self.inner.try_lock() else {
                return kResultFalse;
            };
            let want = state != 0;
            if want == inner.processing {
                return kResultOk;
            }
            if let Some(dsp) = inner.state.as_mut() {
                if want {
                    L::start_processing(dsp, &self.params);
                } else {
                    L::stop_processing(dsp, &self.params);
                }
            }
            inner.processing = want;
            kResultOk
        })
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        unsafe { self.process_audio(data) }
    }

    unsafe fn getTailSamples(&self) -> uint32 {
        self.tail.load(Ordering::Relaxed)
    }
}

impl<L: PluginLogic> IEditControllerTrait for Component<L> {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        // Single component: the component state IS the param state.
        load_state::<L>(&self.params, state)
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        // No controller-only state beyond params.
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> int32 {
        self.params.count() as int32
    }

    unsafe fn getParameterInfo(&self, paramIndex: int32, info: *mut ParameterInfo) -> tresult {
        if info.is_null() || paramIndex < 0 {
            return kInvalidArgument;
        }
        let infos = self.params.param_infos();
        let Some(meta) = infos.get(paramIndex as usize) else {
            return kInvalidArgument;
        };
        // SAFETY: non-null, host-owned out struct per spec.
        fill_parameter_info(meta, unsafe { &mut *info });
        kResultOk
    }

    unsafe fn getParamStringByValue(
        &self,
        id: ParamID,
        valueNormalized: ParamValue,
        string: *mut String128,
    ) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let Some(meta) = self.find_info(id) else {
            return kInvalidArgument;
        };
        let plain = meta.range.denormalize(valueNormalized);
        let text = self
            .params
            .format_value(id, plain)
            .unwrap_or_else(|| format!("{plain:.2}"));
        // SAFETY: non-null, host-owned out buffer per spec.
        write_string128(unsafe { &mut *string }, &text);
        kResultOk
    }

    unsafe fn getParamValueByString(
        &self,
        id: ParamID,
        string: *mut TChar,
        valueNormalized: *mut ParamValue,
    ) -> tresult {
        if string.is_null() || valueNormalized.is_null() {
            return kInvalidArgument;
        }
        let Some(meta) = self.find_info(id) else {
            return kInvalidArgument;
        };
        // SAFETY: non-null NUL-terminated host string per spec.
        let text = unsafe { read_tchar(string) };
        let Some(plain) = self.params.parse_value(id, &text) else {
            return kResultFalse;
        };
        // SAFETY: non-null, host-owned out value per spec.
        unsafe { *valueNormalized = meta.range.normalize(plain) };
        kResultOk
    }

    unsafe fn normalizedParamToPlain(
        &self,
        id: ParamID,
        valueNormalized: ParamValue,
    ) -> ParamValue {
        self.find_info(id).map_or(valueNormalized, |meta| {
            meta.range.denormalize(valueNormalized)
        })
    }

    unsafe fn plainParamToNormalized(&self, id: ParamID, plainValue: ParamValue) -> ParamValue {
        self.find_info(id)
            .map_or(plainValue, |meta| meta.range.normalize(plainValue))
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        self.params.get_normalized(id).unwrap_or(0.0)
    }

    unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
        self.params.set_normalized_returning_normalized(id, value);
        kResultOk
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        *self
            .gui
            .handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = if handler.is_null() {
            None
        } else {
            Some(handler)
        };
        kResultOk
    }

    unsafe fn createView(&self, name: FIDString) -> *mut IPlugView {
        // Spec: primary view is named "editor". Empty/null accepted as same.
        if !name.is_null() {
            // SAFETY: host C string for the view name.
            let name = unsafe { CStr::from_ptr(name) };
            if !name.to_bytes().is_empty() && name.to_bytes() != b"editor" {
                return ptr::null_mut();
            }
        }
        let has_editor = self
            .gui
            .editor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if !has_editor {
            return ptr::null_mut();
        }
        gui::PlugView::create(Arc::clone(&self.gui))
    }
}

// ---------------------------------------------------------------------------
// MIDI input helpers
// ---------------------------------------------------------------------------

/// Silence valid host f32 outputs when ownership or event capacity is exhausted.
unsafe fn silence_outputs(data: &ProcessData) {
    if data.symbolicSampleSize != kSample32 as int32 || data.outputs.is_null() {
        return;
    }
    for b in 0..data.numOutputs.max(0) as usize {
        let bus = unsafe { &mut *data.outputs.add(b) };
        let channels = unsafe { bus.__field0.channelBuffers32 };
        if channels.is_null() {
            continue;
        }
        for ch in 0..bus.numChannels.max(0) as usize {
            let output = unsafe { *channels.add(ch) };
            if !output.is_null() {
                unsafe { std::ptr::write_bytes(output, 0, data.numSamples.max(0) as usize) };
            }
        }
        bus.silenceFlags = u64::MAX;
    }
}

/// Write one block into host output pointers (main + optional aux, ≤4 ch).
#[allow(clippy::too_many_arguments)]
unsafe fn run_process_chunk<L: PluginLogic>(
    state: &mut L::DspState,
    params: &L::Params,
    in_refs: &[&[f32]],
    out_ptrs: [*mut f32; MAX_AUDIO_CH],
    out_ch: usize,
    main_out_ch: usize,
    t0: usize,
    chunk_len: usize,
    main_in_ch: usize,
    sidechain_in_ch: usize,
    ctx: &mut ProcessContext,
) -> aura_core::ProcessStatus {
    unsafe fn slice_out<'a>(p: *mut f32, t0: usize, n: usize) -> &'a mut [f32] {
        unsafe { std::slice::from_raw_parts_mut(p.add(t0), n) }
    }
    let main_out = main_out_ch.min(out_ch);
    match out_ch {
        1 => {
            let mut s0 = unsafe { slice_out(out_ptrs[0], t0, chunk_len) };
            let mut outs = [&mut s0 as &mut [f32]];
            let mut buffer = unsafe {
                AudioBuffer::from_slices_with_buses_unchecked(
                    in_refs,
                    &mut outs,
                    chunk_len,
                    main_in_ch,
                    sidechain_in_ch,
                    main_out,
                )
            };
            L::process(state, params, &mut buffer, ctx)
        }
        2 => {
            let mut s0 = unsafe { slice_out(out_ptrs[0], t0, chunk_len) };
            let mut s1 = unsafe { slice_out(out_ptrs[1], t0, chunk_len) };
            let mut outs = [&mut s0 as &mut [f32], &mut s1];
            let mut buffer = unsafe {
                AudioBuffer::from_slices_with_buses_unchecked(
                    in_refs,
                    &mut outs,
                    chunk_len,
                    main_in_ch,
                    sidechain_in_ch,
                    main_out,
                )
            };
            L::process(state, params, &mut buffer, ctx)
        }
        3 => {
            let mut s0 = unsafe { slice_out(out_ptrs[0], t0, chunk_len) };
            let mut s1 = unsafe { slice_out(out_ptrs[1], t0, chunk_len) };
            let mut s2 = unsafe { slice_out(out_ptrs[2], t0, chunk_len) };
            let mut outs = [&mut s0 as &mut [f32], &mut s1, &mut s2];
            let mut buffer = unsafe {
                AudioBuffer::from_slices_with_buses_unchecked(
                    in_refs,
                    &mut outs,
                    chunk_len,
                    main_in_ch,
                    sidechain_in_ch,
                    main_out,
                )
            };
            L::process(state, params, &mut buffer, ctx)
        }
        4 => {
            let mut s0 = unsafe { slice_out(out_ptrs[0], t0, chunk_len) };
            let mut s1 = unsafe { slice_out(out_ptrs[1], t0, chunk_len) };
            let mut s2 = unsafe { slice_out(out_ptrs[2], t0, chunk_len) };
            let mut s3 = unsafe { slice_out(out_ptrs[3], t0, chunk_len) };
            let mut outs = [&mut s0 as &mut [f32], &mut s1, &mut s2, &mut s3];
            let mut buffer = unsafe {
                AudioBuffer::from_slices_with_buses_unchecked(
                    in_refs,
                    &mut outs,
                    chunk_len,
                    main_in_ch,
                    sidechain_in_ch,
                    main_out,
                )
            };
            L::process(state, params, &mut buffer, ctx)
        }
        _ => aura_core::ProcessStatus::Error,
    }
}

/// Drain the host input event list into `midi` (note on/off only).
unsafe fn collect_input_events(events: *mut IEventList, midi: &mut MidiBuffer) {
    // SAFETY: host guarantees `events` is valid for this process call;
    // ComRef does not touch the refcount.
    let Some(events) = (unsafe { ComRef::from_raw(events) }) else {
        return;
    };
    let count = unsafe { events.getEventCount() };
    for i in 0..count {
        // SAFETY: plain-C out struct, fully overwritten by getEvent on success.
        let mut ev: Event = unsafe { std::mem::zeroed() };
        if unsafe { events.getEvent(i, &mut ev) } != kResultOk {
            continue;
        }
        let offset = ev.sampleOffset.max(0) as u32;
        let msg = match u32::from(ev.r#type) {
            t if t == EventTypes_::kNoteOnEvent as u32 => {
                // SAFETY: union field valid for kNoteOnEvent.
                let n = unsafe { ev.__field0.noteOn };
                note_to_midi(true, n.channel, n.pitch, n.velocity)
            }
            t if t == EventTypes_::kNoteOffEvent as u32 => {
                // SAFETY: union field valid for kNoteOffEvent.
                let n = unsafe { ev.__field0.noteOff };
                note_to_midi(false, n.channel, n.pitch, n.velocity)
            }
            _ => None,
        };
        if let Some(msg) = msg
            && accept_midi_event(midi.len(), true)
        {
            midi.push(offset, msg);
        }
    }
}

/// Map a VST3 note event into channel MIDI (velocity 0..=127), same
/// conventions as the CLAP wrapper.
fn note_to_midi(is_on: bool, channel: i16, pitch: i16, velocity: f32) -> Option<MidiMessage> {
    if !(0..=127).contains(&pitch) {
        return None;
    }
    let channel = channel.clamp(0, 15) as u8;
    let velocity = (f64::from(velocity) * 127.0).round().clamp(0.0, 127.0) as u8;
    if is_on {
        Some(MidiMessage::note_on(channel, pitch as u8, velocity.max(1)))
    } else {
        Some(MidiMessage::note_off(channel, pitch as u8, velocity))
    }
}

fn fill_note_offs(midi: &mut MidiBuffer) {
    midi.clear();
    for channel in 0..16 {
        for pitch in 0..128 {
            midi.push(0, MidiMessage::note_off(channel, pitch, 0));
        }
    }
}

/// VST3 has no channel MIDI CC output here. A bounded note-off sweep releases
/// voices after discarded events without depending on CC120/123 support.
unsafe fn recover_output_events(events: *mut IEventList, midi: &mut MidiBuffer) {
    if events.is_null() {
        return;
    }
    fill_note_offs(midi);
    unsafe { emit_output_events(events, midi) };
    midi.clear();
}

/// Push plugin-generated MIDI events to the host's VST3 output event list.
unsafe fn emit_output_events(events: *mut IEventList, midi: &MidiBuffer) {
    let Some(events) = (unsafe { ComRef::from_raw(events) }) else {
        return;
    };
    for ev in midi.iter() {
        let mut vst_ev: Event = unsafe { std::mem::zeroed() };
        vst_ev.busIndex = 0;
        vst_ev.sampleOffset = ev.sample_offset as int32;
        vst_ev.flags = 0;
        match ev.message.status {
            MidiStatus::NoteOn if ev.message.data2 > 0 => {
                vst_ev.r#type = EventTypes_::kNoteOnEvent as u16;
                vst_ev.__field0.noteOn = NoteOnEvent {
                    channel: i16::from(ev.message.channel),
                    pitch: i16::from(ev.message.data1),
                    tuning: 0.0,
                    velocity: f32::from(ev.message.data2) / 127.0,
                    length: 0,
                    noteId: -1,
                };
                unsafe { events.addEvent(&mut vst_ev) };
            }
            MidiStatus::NoteOn | MidiStatus::NoteOff => {
                vst_ev.r#type = EventTypes_::kNoteOffEvent as u16;
                vst_ev.__field0.noteOff = NoteOffEvent {
                    channel: i16::from(ev.message.channel),
                    pitch: i16::from(ev.message.data1),
                    velocity: f32::from(ev.message.data2) / 127.0,
                    noteId: -1,
                    tuning: 0.0,
                };
                unsafe { events.addEvent(&mut vst_ev) };
            }
            _ => {
                // Non-note messages are not emitted by the VST3 wrapper yet
                // (would need LegacyMIDICCOutEvent or DataEvent support).
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bus / speaker helpers
// ---------------------------------------------------------------------------

fn speaker_channel_count(arr: SpeakerArrangement) -> u32 {
    use vst3::Steinberg::Vst::SpeakerArr::{kMono, kStereo};
    if arr == kMono {
        1
    } else if arr == kStereo {
        2
    } else {
        // Fall back to popcount of speaker bits for exotic layouts we reject.
        arr.count_ones()
    }
}

fn arrangement_for_channels(n: u32) -> Option<SpeakerArrangement> {
    use vst3::Steinberg::Vst::SpeakerArr::{kMono, kStereo};
    match n {
        1 => Some(kMono),
        2 => Some(kStereo),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Param / state / transport helpers
// ---------------------------------------------------------------------------

fn fill_parameter_info(meta: &ParamInfo, out: &mut ParameterInfo) {
    out.id = meta.id;
    write_string128(&mut out.title, meta.name);
    write_string128(&mut out.shortTitle, meta.short_name);
    write_string128(&mut out.units, meta.unit.as_str());
    let stepped = matches!(
        meta.kind,
        ParamValueKind::Int | ParamValueKind::Bool | ParamValueKind::Enum
    );
    out.stepCount = if stepped {
        meta.range.step_count().map_or(
            // Bool fallback when the range isn't discrete.
            int32::from(meta.kind == ParamValueKind::Bool),
            |n| n.get() as int32,
        )
    } else {
        0
    };
    out.defaultNormalizedValue = meta.range.normalize(meta.default_plain);
    out.unitId = kRootUnitId;
    let mut flags: int32 = 0;
    if meta.flags.contains(ParamFlags::AUTOMATABLE) {
        flags |= kCanAutomate;
    }
    if meta.flags.contains(ParamFlags::HIDDEN) {
        flags |= kIsHidden;
    }
    if meta.flags.contains(ParamFlags::READONLY) {
        flags |= kIsReadOnly;
    }
    if meta.flags.contains(ParamFlags::IS_BYPASS) {
        flags |= kIsBypass;
    }
    if meta.kind == ParamValueKind::Enum {
        flags |= kIsList;
    }
    out.flags = flags;
}

fn map_process_mode(mode: int32) -> ProcessMode {
    if mode == kPrefetch as int32 {
        ProcessMode::Buffered
    } else if mode == kOffline as int32 {
        ProcessMode::Offline
    } else {
        ProcessMode::Realtime
    }
}

fn map_transport(ctx: &vst3::Steinberg::Vst::ProcessContext) -> Transport {
    let s = ctx.state;
    let has = |flag: u32| s & flag != 0;
    let time_sig = has(kTimeSigValid as u32)
        .then_some((ctx.timeSigNumerator as u16, ctx.timeSigDenominator as u16));
    let bar_number = if has(kBarPositionValid as u32)
        && let Some((num, den)) = time_sig
        && den > 0
    {
        let quarters_per_bar = f64::from(num) * 4.0 / f64::from(den);
        Some((ctx.barPositionMusic / quarters_per_bar).floor() as i32)
    } else {
        None
    };
    Transport {
        playing: has(kPlaying as u32),
        recording: has(kRecording as u32),
        loop_active: has(kCycleActive as u32),
        tempo: has(kTempoValid as u32).then_some(ctx.tempo),
        position_beats: has(kProjectTimeMusicValid as u32).then_some(ctx.projectTimeMusic),
        position_seconds: (ctx.sampleRate > 0.0)
            .then_some(ctx.projectTimeSamples as f64 / ctx.sampleRate),
        loop_beats: has(kCycleValid as u32).then_some((ctx.cycleStartMusic, ctx.cycleEndMusic)),
        time_signature: time_sig,
        bar_number,
    }
}

/// Read a host stream to EOF.
unsafe fn read_stream(stream: *mut IBStream) -> Option<Vec<u8>> {
    // SAFETY: host passes a valid IBStream; ComRef does not touch the refcount.
    let stream = unsafe { ComRef::from_raw(stream) }?;
    let mut blob = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let mut num_read: int32 = 0;
        // SAFETY: `chunk` is a valid writable buffer of `chunk.len()` bytes.
        let result = unsafe {
            stream.read(
                chunk.as_mut_ptr().cast::<c_void>(),
                chunk.len() as int32,
                &mut num_read,
            )
        };
        if result != kResultOk || num_read <= 0 {
            break;
        }
        blob.extend_from_slice(&chunk[..num_read as usize]);
        if (num_read as usize) < chunk.len() {
            break;
        }
    }
    Some(blob)
}

fn load_state<L: PluginLogic>(params: &L::Params, stream: *mut IBStream) -> tresult {
    host_callback_with("VST3", "state_load", kInternalError, || {
        load_state_inner::<L>(params, stream)
    })
}

fn load_state_inner<L: PluginLogic>(params: &L::Params, stream: *mut IBStream) -> tresult {
    let Some(blob) = (unsafe { read_stream(stream) }) else {
        return kInvalidArgument;
    };
    if L::load_state_with_context(params, StateContext::Project, &blob) {
        kResultOk
    } else {
        kResultFalse
    }
}

fn save_state<L: PluginLogic>(params: &L::Params, stream: *mut IBStream) -> tresult {
    host_callback_with("VST3", "state_save", kInternalError, || {
        // SAFETY: host passes a valid IBStream; ComRef does not touch the refcount.
        let Some(stream) = (unsafe { ComRef::from_raw(stream) }) else {
            return kInvalidArgument;
        };
        let blob = L::save_state_with_context(params, StateContext::Project);
        let mut written: int32 = 0;
        // SAFETY: `blob` is a valid readable buffer of `blob.len()` bytes; the
        // stream only reads from it.
        let result = unsafe {
            stream.write(
                blob.as_ptr().cast_mut().cast::<c_void>(),
                blob.len() as int32,
                &mut written,
            )
        };
        if result == kResultOk && written as usize == blob.len() {
            kResultOk
        } else {
            kInternalError
        }
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::tuid_bytes;

    #[test]
    fn tuid_deterministic() {
        assert_eq!(
            tuid_bytes("com.lxaudiolabs.smoke-gain"),
            tuid_bytes("com.lxaudiolabs.smoke-gain")
        );
    }

    #[test]
    fn tuid_differs_for_different_strings() {
        assert_ne!(
            tuid_bytes("com.lxaudiolabs.gain"),
            tuid_bytes("com.lxaudiolabs.eq")
        );
        // Never the all-zero TUID for a non-empty string.
        assert!(tuid_bytes("com.lxaudiolabs.gain").iter().any(|b| *b != 0));
    }

    #[test]
    fn tuid_gl_suffix_differs_from_base() {
        assert_ne!(
            tuid_bytes("com.lx.gain"),
            tuid_bytes("com.lx.gain-gl"),
            "OpenGL ship must get a distinct VST3 CID"
        );
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};

    #[derive(Default)]
    struct LifeParams {
        deactivated: AtomicU8,
    }
    impl aura_params::__private::Sealed for LifeParams {}
    impl Params for LifeParams {
        fn param_infos(&self) -> Vec<ParamInfo> {
            vec![]
        }
        fn count(&self) -> usize {
            0
        }
        fn get_normalized(&self, _: u32) -> Option<f64> {
            None
        }
        fn set_normalized(&self, _: u32, _: f64) {}
        fn get_plain(&self, _: u32) -> Option<f64> {
            None
        }
        fn set_plain(&self, _: u32, _: f64) {}
        fn format_value(&self, _: u32, _: f64) -> Option<String> {
            None
        }
        fn parse_value(&self, _: u32, _: &str) -> Option<f64> {
            None
        }
        fn snap_smoothers(&self) {}
        fn set_sample_rate(&self, _: f64) {}
        fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
            (vec![], vec![])
        }
        fn restore_values(&self, _: &[(u32, f64)]) {}
    }

    struct LifeState {
        started: u8,
        stopped: u8,
    }

    struct LifePlugin;
    impl PluginLogic for LifePlugin {
        type Params = LifeParams;
        type DspState = LifeState;
        fn info() -> aura_core::PluginInfo {
            aura_core::PluginInfo::new("life", "test", "1", "life")
        }
        fn init(_: &LifeParams, _: f64) -> LifeState {
            LifeState {
                started: 0,
                stopped: 0,
            }
        }
        fn reset(_: &mut LifeState, _: &LifeParams, _: &AudioConfig) {}
        fn process(
            _: &mut LifeState,
            _: &LifeParams,
            _: &mut AudioBuffer<'_, f32>,
            _: &mut ProcessContext,
        ) -> aura_core::ProcessStatus {
            aura_core::ProcessStatus::Continue
        }
        fn start_processing(state: &mut LifeState, _: &LifeParams) {
            state.started = state.started.saturating_add(1);
        }
        fn stop_processing(state: &mut LifeState, _: &LifeParams) {
            state.stopped = state.stopped.saturating_add(1);
        }
        fn deactivate(_: &mut LifeState, params: &LifeParams) {
            params.deactivated.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn activate() -> Component<LifePlugin> {
        let c = Component::new();
        let mut setup: ProcessSetup = unsafe { std::mem::zeroed() };
        setup.sampleRate = 48_000.0;
        setup.maxSamplesPerBlock = 64;
        setup.symbolicSampleSize = kSample32 as int32;
        unsafe {
            assert_eq!(c.setupProcessing(&mut setup), kResultOk);
            assert_eq!(c.setActive(1), kResultOk);
        }
        c
    }

    #[test]
    fn set_processing_calls_start_and_stop_once() {
        let c = activate();
        unsafe {
            assert_eq!(c.setProcessing(1), kResultOk);
            assert_eq!(c.setProcessing(1), kResultOk);
        }
        {
            let inner = c.inner.try_lock().unwrap();
            let state = inner.state.as_ref().unwrap();
            assert_eq!(state.started, 1);
            assert_eq!(state.stopped, 0);
        }
        unsafe {
            assert_eq!(c.setProcessing(0), kResultOk);
            assert_eq!(c.setProcessing(0), kResultOk);
        }
        let inner = c.inner.try_lock().unwrap();
        let state = inner.state.as_ref().unwrap();
        assert_eq!(state.started, 1);
        assert_eq!(state.stopped, 1);
    }

    #[test]
    fn set_active_off_calls_deactivate_then_drops_dsp() {
        let c = activate();
        unsafe {
            assert_eq!(c.setProcessing(1), kResultOk);
            assert_eq!(c.setActive(0), kResultOk);
        }
        assert_eq!(c.params.deactivated.load(Ordering::Relaxed), 1);
        {
            let inner = c.inner.try_lock().unwrap();
            assert!(inner.state.is_none());
            assert!(!inner.active);
            assert!(!inner.processing);
        }
        unsafe {
            assert_eq!(c.setActive(0), kResultOk);
        }
        assert_eq!(c.params.deactivated.load(Ordering::Relaxed), 1);
    }
}

#[cfg(test)]
mod realtime_tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct CountingAllocator;
    thread_local! { static HEAP_OPS: Cell<Option<usize>> = const { Cell::new(None) }; }
    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;
    fn count_heap() {
        HEAP_OPS.with(|n| {
            if let Some(v) = n.get() {
                n.set(Some(v + 1));
            }
        });
    }
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            count_heap();
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            count_heap();
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            count_heap();
            unsafe { System.realloc(p, l, n) }
        }
    }
    #[derive(Default)]
    struct TestParams(AtomicBool, AtomicUsize);
    impl aura_params::__private::Sealed for TestParams {}
    impl Params for TestParams {
        fn param_infos(&self) -> Vec<ParamInfo> {
            vec![]
        }
        fn count(&self) -> usize {
            0
        }
        fn get_normalized(&self, _: u32) -> Option<f64> {
            None
        }
        fn set_normalized(&self, _: u32, _: f64) {}
        fn get_plain(&self, _: u32) -> Option<f64> {
            None
        }
        fn set_plain(&self, _: u32, _: f64) {}
        fn format_value(&self, _: u32, _: f64) -> Option<String> {
            None
        }
        fn parse_value(&self, _: u32, _: &str) -> Option<f64> {
            None
        }
        fn snap_smoothers(&self) {}
        fn set_sample_rate(&self, _: f64) {}
        fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
            (vec![], vec![])
        }
        fn restore_values(&self, _: &[(u32, f64)]) {}
    }
    struct TestEvents(AtomicUsize);
    impl Class for TestEvents {
        type Interfaces = (IEventList,);
    }
    impl IEventListTrait for TestEvents {
        unsafe fn getEventCount(&self) -> int32 {
            5000
        }
        unsafe fn getEvent(&self, _: int32, event: *mut Event) -> tresult {
            let event = unsafe { &mut *event };
            *event = unsafe { std::mem::zeroed() };
            event.r#type = EventTypes_::kNoteOnEvent as u16;
            event.__field0.noteOn = NoteOnEvent {
                channel: 0,
                pitch: 60,
                tuning: 0.0,
                velocity: 1.0,
                length: 0,
                noteId: -1,
            };
            kResultOk
        }
        unsafe fn addEvent(&self, event: *mut Event) -> tresult {
            assert_eq!(
                unsafe { (*event).r#type },
                EventTypes_::kNoteOffEvent as u16
            );
            self.0.fetch_add(1, Ordering::Relaxed);
            kResultOk
        }
    }
    struct TestLogic;
    impl PluginLogic for TestLogic {
        type Params = TestParams;
        type DspState = u32;
        fn info() -> aura_core::PluginInfo {
            let mut info = aura_core::PluginInfo::new("test", "test", "1", "test");
            info.accepts_midi_in = true;
            info.emits_midi = true;
            info
        }
        fn init(_: &TestParams, _: f64) -> u32 {
            7
        }
        fn reset(_: &mut u32, _: &TestParams, _: &AudioConfig) {}
        fn process(
            state: &mut u32,
            params: &TestParams,
            buffer: &mut AudioBuffer<'_, f32>,
            ctx: &mut ProcessContext,
        ) -> aura_core::ProcessStatus {
            if params.0.load(Ordering::Relaxed) {
                for _ in 0..5000 {
                    ctx.midi_out.push(0, MidiMessage::note_on(0, 60, 64));
                }
            }
            params.1.store(
                ctx.midi
                    .iter()
                    .filter(|ev| ev.message.status == MidiStatus::NoteOff)
                    .count(),
                Ordering::Relaxed,
            );
            *state += 1;
            for ch in 0..buffer.num_outputs() {
                buffer.output(ch).fill(0.5);
            }
            aura_core::ProcessStatus::Continue
        }
        fn latency(s: &u32) -> u32 {
            *s
        }
        fn tail_length(s: &u32) -> u32 {
            *s + 10
        }
    }
    fn prepared() -> Component<TestLogic> {
        let c = Component::new();
        let mut setup: ProcessSetup = unsafe { std::mem::zeroed() };
        setup.sampleRate = 48_000.0;
        setup.maxSamplesPerBlock = 64;
        setup.symbolicSampleSize = kSample32 as int32;
        unsafe {
            assert_eq!(c.setupProcessing(&mut setup), kResultOk);
            assert_eq!(c.setActive(1), kResultOk);
            assert_eq!(c.setProcessing(1), kResultOk);
        }
        c
    }
    fn block() -> ProcessData {
        let mut data: ProcessData = unsafe { std::mem::zeroed() };
        data.numSamples = 64;
        data.symbolicSampleSize = kSample32 as int32;
        data
    }
    #[test]
    fn complete_process_callback_does_not_touch_heap() {
        let c = prepared();
        let mut left = [0.0_f32; 64];
        let mut right = [0.0_f32; 64];
        let mut channels = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut bus: vst3::Steinberg::Vst::AudioBusBuffers = unsafe { std::mem::zeroed() };
        bus.numChannels = 2;
        bus.__field0.channelBuffers32 = channels.as_mut_ptr();
        let mut data = block();
        data.numOutputs = 1;
        data.outputs = &mut bus;
        HEAP_OPS.with(|n| n.set(Some(0)));
        let result = unsafe { c.process(&mut data) };
        let operations = HEAP_OPS.with(|n| n.replace(None).unwrap());
        assert_eq!(result, kResultOk);
        assert_eq!(left, [0.5; 64]);
        assert_eq!(operations, 0, "complete callback allocated or deallocated");
        unsafe {
            assert_eq!(c.getLatencySamples(), 8);
            assert_eq!(c.getTailSamples(), 18);
        }
    }
    #[test]
    fn overflowing_plugin_output_is_bounded_and_silenced() {
        let c = prepared();
        c.params.0.store(true, Ordering::Relaxed);
        let mut left = [0.0_f32; 64];
        let mut right = [0.0_f32; 64];
        let mut channels = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut bus: vst3::Steinberg::Vst::AudioBusBuffers = unsafe { std::mem::zeroed() };
        bus.numChannels = 2;
        bus.__field0.channelBuffers32 = channels.as_mut_ptr();
        let mut data = block();
        data.numOutputs = 1;
        data.outputs = &mut bus;
        HEAP_OPS.with(|n| n.set(Some(0)));
        let result = unsafe { c.process(&mut data) };
        let operations = HEAP_OPS.with(|n| n.replace(None).unwrap());
        assert_eq!(result, kResultFalse);
        assert_eq!(left, [0.0; 64]);
        assert_eq!(operations, 0, "complete callback allocated or deallocated");
        unsafe {
            assert_eq!(c.getLatencySamples(), 8);
            assert_eq!(c.getTailSamples(), 18);
        }
    }
    #[test]
    fn overflowing_host_input_releases_internal_and_external_notes() {
        let c = prepared();
        let events = ComWrapper::new(TestEvents(AtomicUsize::new(0)));
        let interface = events.to_com_ptr::<IEventList>().unwrap();
        let mut left = [0.0_f32; 64];
        let mut right = [0.0_f32; 64];
        let mut channels = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut bus: vst3::Steinberg::Vst::AudioBusBuffers = unsafe { std::mem::zeroed() };
        bus.numChannels = 2;
        bus.__field0.channelBuffers32 = channels.as_mut_ptr();
        let mut data = block();
        data.numOutputs = 1;
        data.outputs = &mut bus;
        data.inputEvents = interface.as_ptr();
        data.outputEvents = interface.as_ptr();
        HEAP_OPS.with(|n| n.set(Some(0)));
        let result = unsafe { c.process(&mut data) };
        let operations = HEAP_OPS.with(|n| n.replace(None).unwrap());
        assert_eq!(result, kResultFalse);
        assert_eq!(left, [0.0; 64]);
        assert_eq!(operations, 0, "complete callback allocated or deallocated");
        assert_eq!(c.params.1.load(Ordering::Relaxed), 2048);
        assert_eq!(events.0.load(Ordering::Relaxed), 2048);
    }
    #[test]
    fn contended_process_returns_without_waiting_for_owner() {
        let c = prepared();
        let _owner = c.inner.try_lock().unwrap();
        // Same-thread contention would deadlock with a blocking lock.
        assert_eq!(unsafe { c.process(&mut block()) }, kResultFalse);
        unsafe {
            assert_eq!(c.getLatencySamples(), 7);
            assert_eq!(c.getTailSamples(), 17);
            let mut arrangement = 0;
            assert_eq!(
                c.getBusArrangement(kOutput as BusDirection, 0, &mut arrangement),
                kResultOk
            );
            assert_eq!(arrangement, vst3::Steinberg::Vst::SpeakerArr::kStereo);
            assert_eq!(c.setProcessing(0), kResultFalse);
            assert_eq!(c.setActive(0), kResultFalse);
        }
    }
}
