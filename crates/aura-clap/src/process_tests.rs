use super::*;
use std::collections::VecDeque;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}
struct CountingAllocator;
fn count_allocation() {
    let _ = ALLOCATIONS.try_with(|count| {
        if let Some(n) = count.get() {
            count.set(Some(n + 1));
        }
    });
}
// SAFETY: All operations preserve System's pointer/layout contract.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count_allocation();
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn counted<R>(body: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATIONS.with(|n| n.set(Some(0)));
    let result = body();
    let count = ALLOCATIONS.with(|n| n.replace(None).unwrap());
    (result, count)
}

#[test]
fn rejected_gui_events_retry_in_order_without_allocator() {
    unsafe extern "C" fn reject(_: *const clap_output_events, _: *const clap_event_header) -> bool {
        false
    }
    unsafe extern "C" fn accept(
        list: *const clap_output_events,
        event: *const clap_event_header,
    ) -> bool {
        let out = unsafe { &mut *((*list).ctx.cast::<Vec<u16>>()) };
        out.push(unsafe { (*event).type_ });
        true
    }
    let queue = ParamEventQueue::default();
    queue.push(ParamEvent::GestureBegin(1));
    queue.push(ParamEvent::Value { id: 1, plain: 0.75 });
    queue.push(ParamEvent::GestureEnd(1));
    let mut accepted: Vec<u16> = Vec::with_capacity(3);
    let mut out = clap_output_events {
        ctx: (&raw mut accepted).cast(),
        try_push: Some(reject),
    };
    let ((), allocations) = counted(|| unsafe { emit_param_events(&queue, &out) });
    out.try_push = Some(accept);
    unsafe { emit_param_events(&queue, &out) };
    assert_eq!(
        accepted,
        [
            CLAP_EVENT_PARAM_GESTURE_BEGIN,
            CLAP_EVENT_PARAM_VALUE,
            CLAP_EVENT_PARAM_GESTURE_END
        ]
    );
    assert_eq!(allocations, 0);
}

#[derive(Default)]
struct TestParams;

impl aura_params::__private::Sealed for TestParams {}

impl Params for TestParams {
    fn param_infos(&self) -> Vec<ParamInfo> {
        vec![ParamInfo {
            id: 1,
            name: "Split",
            short_name: "Split",
            group: "",
            range: ParamRange::Linear { min: 0.0, max: 1.0 },
            default_plain: 0.0,
            flags: ParamFlags::CHUNKED,
            unit: aura_params::ParamUnit::None,
            kind: aura_params::ParamValueKind::Float,
            midi_map: None,
            midi_channel: None,
        }]
    }
    fn count(&self) -> usize {
        1
    }
    fn get_plain(&self, _: u32) -> Option<f64> {
        Some(0.0)
    }
    fn get_normalized(&self, _: u32) -> Option<f64> {
        Some(0.0)
    }
    fn set_plain(&self, _: u32, _: f64) {}
    fn set_normalized(&self, _: u32, _: f64) {}
    fn format_value(&self, _: u32, _: f64) -> Option<String> {
        None
    }
    fn parse_value(&self, _: u32, _: &str) -> Option<f64> {
        None
    }
    fn snap_smoothers(&self) {}
    fn set_sample_rate(&self, _: f64) {}
    fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
        (vec![1], vec![0.0])
    }
    fn restore_values(&self, _: &[(u32, f64)]) {}
}

struct StatusPlugin;

impl PluginLogic for StatusPlugin {
    type Params = TestParams;
    type DspState = VecDeque<ProcessStatus>;

    fn info() -> aura_core::PluginInfo {
        aura_core::PluginInfo::new("Status", "Test", "0.1.0", "status")
    }

    fn init(_: &Self::Params, _: f64) -> Self::DspState {
        VecDeque::new()
    }

    fn reset(_: &mut Self::DspState, _: &Self::Params, _: &AudioConfig) {}

    fn process(
        state: &mut Self::DspState,
        _: &Self::Params,
        _: &mut AudioBuffer<'_, f32>,
        _: &mut ProcessContext,
    ) -> ProcessStatus {
        #[cfg(target_arch = "x86_64")]
        {
            #[allow(deprecated)]
            // SAFETY: MXCSR is available on all x86_64 targets.
            let csr = unsafe { std::arch::x86_64::_mm_getcsr() };
            assert_eq!(csr & 0x8040, 0x8040);
        }
        state.pop_front().expect("unexpected process chunk")
    }
}

unsafe extern "C" fn event_count(list: *const clap_input_events) -> u32 {
    unsafe { &*((*list).ctx.cast::<Vec<clap_event_param_value>>()) }.len() as u32
}

unsafe extern "C" fn event_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    let events = unsafe { &*((*list).ctx.cast::<Vec<clap_event_param_value>>()) };
    &events[index as usize].header
}

fn process_status(statuses: &[ProcessStatus]) -> clap_process_status {
    let mut events: Vec<_> = (1..statuses.len())
        .map(|i| clap_event_param_value {
            header: clap_event_header {
                size: size_of::<clap_event_param_value>() as u32,
                time: i as u32 * 8,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_VALUE,
                flags: 0,
            },
            param_id: 1,
            cookie: ptr::null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value: 0.5,
        })
        .collect();
    let input = clap_input_events {
        ctx: (&raw mut events).cast(),
        size: Some(event_count),
        get: Some(event_get),
    };
    // Event-only host buffers exercise the actual CLAP callback and chunking.
    let block = clap_process {
        steady_time: -1,
        frames_count: statuses.len() as u32 * 8,
        transport: ptr::null(),
        audio_inputs: ptr::null(),
        audio_outputs: ptr::null_mut(),
        audio_inputs_count: 0,
        audio_outputs_count: 0,
        in_events: &input,
        out_events: ptr::null(),
    };
    unsafe {
        let plugin =
            factory_create_plugin::<StatusPlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(!plugin.is_null());
        assert!(plugin_init::<StatusPlugin>(plugin));
        assert!(plugin_activate::<StatusPlugin>(
            plugin,
            48_000.0,
            1,
            block.frames_count
        ));
        assert!(plugin_start_processing::<StatusPlugin>(plugin));
        Instance::<StatusPlugin>::from_plugin(plugin).unwrap().state =
            Some(statuses.iter().copied().collect());
        let (result, allocations) = counted(|| plugin_process::<StatusPlugin>(plugin, &block));
        let remaining = Instance::<StatusPlugin>::from_plugin(plugin)
            .unwrap()
            .state
            .as_ref()
            .unwrap()
            .len();
        plugin_stop_processing::<StatusPlugin>(plugin);
        plugin_deactivate::<StatusPlugin>(plugin);
        plugin_destroy::<StatusPlugin>(plugin);
        assert_eq!(allocations, 0, "CLAP callback used allocator");
        let expected_remaining = statuses
            .iter()
            .position(|s| *s == ProcessStatus::Error)
            .map_or(0, |i| statuses.len() - i - 1);
        assert_eq!(remaining, expected_remaining);
        result
    }
}

#[test]
fn sleep_reaches_clap_and_only_all_sleep_chunks_suspend() {
    use ProcessStatus::{Continue, Error, Sleep, TailFinished};
    for (statuses, expected) in [
        (vec![Sleep], clap_sys::process::CLAP_PROCESS_SLEEP),
        (vec![Sleep, Sleep], clap_sys::process::CLAP_PROCESS_SLEEP),
        (vec![Sleep, Continue], CLAP_PROCESS_CONTINUE),
        (vec![Continue, Sleep], CLAP_PROCESS_CONTINUE),
        (vec![Sleep, TailFinished], CLAP_PROCESS_TAIL),
        (vec![TailFinished, Sleep], CLAP_PROCESS_TAIL),
        (vec![Continue], CLAP_PROCESS_CONTINUE),
        (vec![TailFinished], CLAP_PROCESS_TAIL),
        (vec![Continue, TailFinished], CLAP_PROCESS_TAIL),
        (vec![TailFinished, Continue], CLAP_PROCESS_TAIL),
        (vec![Error], CLAP_PROCESS_ERROR),
        (vec![Sleep, Error, Continue], CLAP_PROCESS_ERROR),
        (vec![TailFinished, Error, Sleep], CLAP_PROCESS_ERROR),
    ] {
        assert_eq!(process_status(&statuses), expected, "{statuses:?}");
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
#[allow(deprecated)]
fn process_enables_denormal_mode_and_restores_host_environment() {
    // SAFETY: All operations use valid x86_64 MXCSR values on this thread.
    let saved = unsafe { std::arch::x86_64::_mm_getcsr() };
    unsafe { std::arch::x86_64::_mm_setcsr(saved & !0x8040) };
    let result = process_status(&[ProcessStatus::Continue]);
    let restored = unsafe { std::arch::x86_64::_mm_getcsr() };
    unsafe { std::arch::x86_64::_mm_setcsr(saved) };
    assert_eq!(result, CLAP_PROCESS_CONTINUE);
    assert_eq!(restored, saved & !0x8040);
}

#[test]
fn dense_automation_does_not_grow_callback_scratch() {
    let statuses = vec![ProcessStatus::Continue; 300];
    assert_eq!(process_status(&statuses), CLAP_PROCESS_CONTINUE);
}

unsafe extern "C" fn mod_event_count(list: *const clap_input_events) -> u32 {
    unsafe { &*((*list).ctx.cast::<Vec<clap_event_param_mod>>()) }.len() as u32
}

unsafe extern "C" fn mod_event_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    let events = unsafe { &*((*list).ctx.cast::<Vec<clap_event_param_mod>>()) };
    &events[index as usize].header
}

fn split_mod(time: u32, amount: f64) -> clap_event_param_mod {
    clap_event_param_mod {
        header: clap_event_header {
            size: size_of::<clap_event_param_mod>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: CLAP_EVENT_PARAM_MOD,
            flags: 0,
        },
        param_id: 1,
        cookie: ptr::null_mut(),
        note_id: -1,
        port_index: -1,
        channel: -1,
        key: -1,
        amount,
    }
}

#[test]
fn dense_param_mod_does_not_split_process_even_when_chunked() {
    let mut events: Vec<_> = (1..64).map(|i| split_mod(i, 0.01 * f64::from(i))).collect();
    let input = clap_input_events {
        ctx: (&raw mut events).cast(),
        size: Some(mod_event_count),
        get: Some(mod_event_get),
    };
    let block = clap_process {
        steady_time: -1,
        frames_count: 64,
        transport: ptr::null(),
        audio_inputs: ptr::null(),
        audio_outputs: ptr::null_mut(),
        audio_inputs_count: 0,
        audio_outputs_count: 0,
        in_events: &input,
        out_events: ptr::null(),
    };
    unsafe {
        let plugin =
            factory_create_plugin::<StatusPlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(!plugin.is_null());
        assert!(plugin_init::<StatusPlugin>(plugin));
        assert!(plugin_activate::<StatusPlugin>(plugin, 48_000.0, 1, 64));
        assert!(plugin_start_processing::<StatusPlugin>(plugin));
        Instance::<StatusPlugin>::from_plugin(plugin).unwrap().state =
            Some(std::iter::once(ProcessStatus::Continue).collect());
        let (result, allocations) = counted(|| plugin_process::<StatusPlugin>(plugin, &block));
        let remaining = Instance::<StatusPlugin>::from_plugin(plugin)
            .unwrap()
            .state
            .as_ref()
            .unwrap()
            .len();
        plugin_stop_processing::<StatusPlugin>(plugin);
        plugin_deactivate::<StatusPlugin>(plugin);
        plugin_destroy::<StatusPlugin>(plugin);
        assert_eq!(allocations, 0, "CLAP callback used allocator");
        assert_eq!(remaining, 0, "PARAM_MOD must not split process()");
        assert_eq!(result, CLAP_PROCESS_CONTINUE);
    }
}

struct FloodPlugin;
impl PluginLogic for FloodPlugin {
    type Params = TestParams;
    type DspState = ();
    fn info() -> aura_core::PluginInfo {
        aura_core::PluginInfo {
            emits_midi: true,
            ..StatusPlugin::info()
        }
    }
    fn init(_: &TestParams, _: f64) {}
    fn reset((): &mut (), _: &TestParams, _: &AudioConfig) {}
    fn process(
        (): &mut (),
        _: &TestParams,
        _: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        for _ in 0..=MAX_NOTE_EVENTS {
            ctx.midi_out.push(0, MidiMessage::note_on(0, 60, 100));
        }
        ProcessStatus::Continue
    }
}

#[test]
fn output_overflow_reports_error_without_heap_growth() {
    unsafe {
        let plugin =
            factory_create_plugin::<FloodPlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(plugin_init::<FloodPlugin>(plugin));
        assert!(plugin_activate::<FloodPlugin>(plugin, 48_000.0, 1, 64));
        let block = clap_process {
            steady_time: -1,
            frames_count: 64,
            transport: ptr::null(),
            audio_inputs: ptr::null(),
            audio_outputs: ptr::null_mut(),
            audio_inputs_count: 0,
            audio_outputs_count: 0,
            in_events: ptr::null(),
            out_events: ptr::null(),
        };
        let (status, allocations) = counted(|| plugin_process::<FloodPlugin>(plugin, &block));
        plugin_deactivate::<FloodPlugin>(plugin);
        plugin_destroy::<FloodPlugin>(plugin);
        assert_eq!(status, CLAP_PROCESS_ERROR);
        assert_eq!(allocations, 0);
    }
}

#[derive(Default)]
struct ProbeState {
    notes: usize,
    wildcard_choke: bool,
    last_off: bool,
    recovery_ccs: usize,
    recovery_ump: usize,
    sleep: bool,
}
struct ProbePlugin;
impl PluginLogic for ProbePlugin {
    type Params = TestParams;
    type DspState = ProbeState;
    fn info() -> aura_core::PluginInfo {
        aura_core::PluginInfo {
            accepts_midi_in: true,
            emits_midi: true,
            ..StatusPlugin::info()
        }
    }
    fn init(_: &TestParams, _: f64) -> ProbeState {
        ProbeState::default()
    }
    fn reset(_: &mut ProbeState, _: &TestParams, _: &AudioConfig) {}
    fn process(
        state: &mut ProbeState,
        _: &TestParams,
        _: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        state.notes = ctx.notes.len();
        state.wildcard_choke = ctx.notes.iter().any(|event| {
            event.kind == NoteEventKind::Choke
                && event.note_id == -1
                && event.port_index == -1
                && event.channel == -1
                && event.key == -1
        });
        state.last_off = ctx.notes.iter().last().is_some_and(|event| {
            matches!(event.kind, NoteEventKind::Off { .. }) && event.sample_offset == 63
        });
        state.recovery_ccs = ctx
            .midi
            .iter()
            .filter(|event| {
                event.message.status == aura_core::MidiStatus::ControlChange
                    && [120, 123].contains(&event.message.data1)
            })
            .count();
        state.recovery_ump = ctx
            .ump
            .iter()
            .filter(|event| {
                event.packet.to_midi1().is_some_and(|message| {
                    message.status == aura_core::MidiStatus::ControlChange
                        && [120, 123].contains(&message.data1)
                })
            })
            .count();
        if state.sleep {
            ProcessStatus::Sleep
        } else {
            ProcessStatus::Continue
        }
    }
}

unsafe fn probe_plugin() -> *const clap_plugin {
    unsafe {
        let plugin =
            factory_create_plugin::<ProbePlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(plugin_init::<ProbePlugin>(plugin));
        assert!(plugin_activate::<ProbePlugin>(plugin, 48000.0, 1, 64));
        assert!(plugin_start_processing::<ProbePlugin>(plugin));
        plugin
    }
}
unsafe fn destroy_probe(plugin: *const clap_plugin) {
    unsafe {
        plugin_stop_processing::<ProbePlugin>(plugin);
        plugin_deactivate::<ProbePlugin>(plugin);
        plugin_destroy::<ProbePlugin>(plugin);
    }
}
fn event_block(input: *const clap_input_events, output: *const clap_output_events) -> clap_process {
    clap_process {
        steady_time: -1,
        frames_count: 64,
        transport: ptr::null(),
        audio_inputs: ptr::null(),
        audio_outputs: ptr::null_mut(),
        audio_inputs_count: 0,
        audio_outputs_count: 0,
        in_events: input,
        out_events: output,
    }
}

#[test]
fn excessive_host_input_reports_error_and_releases_internal_and_external_notes_without_heap() {
    unsafe extern "C" fn size(_: *const clap_input_events) -> u32 {
        8193
    }
    unsafe extern "C" fn get(_: *const clap_input_events, _: u32) -> *const clap_event_header {
        ptr::null()
    }
    unsafe extern "C" fn output(
        list: *const clap_output_events,
        header: *const clap_event_header,
    ) -> bool {
        if unsafe { (*header).type_ } == CLAP_EVENT_NOTE_CHOKE {
            let event = unsafe { &*header.cast::<clap_event_note>() };
            if event.note_id == -1 && event.channel == -1 && event.key == -1 {
                unsafe {
                    *(*list).ctx.cast::<bool>() = true;
                }
            }
        }
        true
    }
    let input = clap_input_events {
        ctx: ptr::null_mut(),
        size: Some(size),
        get: Some(get),
    };
    let mut external_choke = false;
    let output = clap_output_events {
        ctx: (&raw mut external_choke).cast(),
        try_push: Some(output),
    };
    unsafe {
        let plugin = probe_plugin();
        let (status, heap) =
            counted(|| plugin_process::<ProbePlugin>(plugin, &event_block(&input, &output)));
        let state = Instance::<ProbePlugin>::from_plugin(plugin)
            .unwrap()
            .state
            .as_ref()
            .unwrap();
        assert!(state.wildcard_choke);
        assert_eq!(state.recovery_ccs, 32);
        assert_eq!(state.recovery_ump, 32);
        assert!(external_choke);
        assert_eq!(status, CLAP_PROCESS_ERROR);
        assert_eq!(heap, 0);
        destroy_probe(plugin);
    }
}

struct ParamTrace {
    accepted: Vec<ParamEvent>,
    allowance: usize,
}
unsafe extern "C" fn trace_params(
    list: *const clap_output_events,
    header: *const clap_event_header,
) -> bool {
    let trace = unsafe { &mut *(*list).ctx.cast::<ParamTrace>() };
    if trace.allowance == 0 {
        return false;
    }
    trace.allowance -= 1;
    let event = match unsafe { (*header).type_ } {
        CLAP_EVENT_PARAM_GESTURE_BEGIN => ParamEvent::GestureBegin(unsafe {
            (*header.cast::<clap_event_param_gesture>()).param_id
        }),
        CLAP_EVENT_PARAM_GESTURE_END => {
            ParamEvent::GestureEnd(unsafe { (*header.cast::<clap_event_param_gesture>()).param_id })
        }
        CLAP_EVENT_PARAM_VALUE => {
            let value = unsafe { &*header.cast::<clap_event_param_value>() };
            ParamEvent::Value {
                id: value.param_id,
                plain: value.value,
            }
        }
        _ => return true,
    };
    trace.accepted.push(event);
    true
}

#[test]
fn saturated_gui_fifo_retries_and_delivers_latest_value_and_gesture_end_without_heap() {
    let queue = ParamEventQueue::with_params([1]);
    queue.push(ParamEvent::GestureBegin(1));
    for value in 0..=5000 {
        queue.push(ParamEvent::Value {
            id: 1,
            plain: f64::from(value),
        });
    }
    queue.push(ParamEvent::GestureEnd(1));
    let mut trace = ParamTrace {
        accepted: Vec::with_capacity(4100),
        allowance: 1,
    };
    let output = clap_output_events {
        ctx: (&raw mut trace).cast(),
        try_push: Some(trace_params),
    };
    let ((), heap) = counted(|| unsafe { emit_param_events(&queue, &output) });
    assert_eq!(heap, 0);
    assert_eq!(trace.accepted, [ParamEvent::GestureBegin(1)]);
    assert!(queue.has_pending());
    // Exhaust FIFO, then reject the coalesced value, exercising both retry paths.
    trace.allowance = 4095;
    let ((), heap) = counted(|| unsafe { emit_param_events(&queue, &output) });
    assert_eq!(heap, 0);
    assert!(queue.has_pending());
    trace.allowance = usize::MAX;
    let ((), heap) = counted(|| unsafe { emit_param_events(&queue, &output) });
    assert_eq!(heap, 0);
    assert!(!queue.has_pending());
    assert_eq!(
        &trace.accepted[trace.accepted.len() - 2..],
        &[
            ParamEvent::Value {
                id: 1,
                plain: 5000.0
            },
            ParamEvent::GestureEnd(1)
        ]
    );
    assert_eq!(
        trace
            .accepted
            .iter()
            .filter(|event| matches!(event, ParamEvent::GestureBegin(_)))
            .count(),
        1
    );
    assert_eq!(
        trace
            .accepted
            .iter()
            .filter(|event| matches!(event, ParamEvent::GestureEnd(_)))
            .count(),
        1
    );
}

#[test]
fn sleeping_plugin_with_rejected_gui_event_remains_awake_without_heap() {
    unsafe extern "C" fn reject(_: *const clap_output_events, _: *const clap_event_header) -> bool {
        false
    }
    let output = clap_output_events {
        ctx: ptr::null_mut(),
        try_push: Some(reject),
    };
    unsafe {
        let plugin = probe_plugin();
        let inst = Instance::<ProbePlugin>::from_plugin(plugin).unwrap();
        inst.state.as_mut().unwrap().sleep = true;
        inst.param_events.push(ParamEvent::GestureBegin(1));
        let (status, heap) =
            counted(|| plugin_process::<ProbePlugin>(plugin, &event_block(ptr::null(), &output)));
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        assert_eq!(heap, 0);
        assert!(
            Instance::<ProbePlugin>::from_plugin(plugin)
                .unwrap()
                .param_events
                .has_pending()
        );
        destroy_probe(plugin);
    }
}

#[test]
fn midi2_fallback_retains_note_off_at_end_of_8192_events_without_heap() {
    unsafe extern "C" fn size(list: *const clap_input_events) -> u32 {
        unsafe { &*(*list).ctx.cast::<Vec<clap_event_midi2>>() }.len() as u32
    }
    unsafe extern "C" fn get(
        list: *const clap_input_events,
        index: u32,
    ) -> *const clap_event_header {
        let events = unsafe { &*(*list).ctx.cast::<Vec<clap_event_midi2>>() };
        &events[index as usize].header
    }
    let mut events: Vec<_> = (0..8192)
        .map(|index| clap_event_midi2 {
            header: clap_event_header {
                size: size_of::<clap_event_midi2>() as u32,
                time: if index == 8191 { 63 } else { 0 },
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_MIDI2,
                flags: 0,
            },
            port_index: 0,
            data: if index == 8191 {
                Ump::midi2_note_off(0, 0, 60, 0).words()
            } else {
                Ump::midi2_note_on(0, 0, 60, 65535).words()
            },
        })
        .collect();
    let input = clap_input_events {
        ctx: (&raw mut events).cast(),
        size: Some(size),
        get: Some(get),
    };
    unsafe {
        let plugin = probe_plugin();
        let (status, heap) =
            counted(|| plugin_process::<ProbePlugin>(plugin, &event_block(&input, ptr::null())));
        let state = Instance::<ProbePlugin>::from_plugin(plugin)
            .unwrap()
            .state
            .as_ref()
            .unwrap();
        assert_eq!(state.notes, 8192);
        assert!(state.last_off);
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        assert_eq!(heap, 0);
        destroy_probe(plugin);
    }
}

struct NotePortPlugin;
impl PluginLogic for NotePortPlugin {
    type Params = TestParams;
    type DspState = ();
    fn info() -> aura_core::PluginInfo {
        aura_core::PluginInfo {
            emits_midi: true,
            ..StatusPlugin::info()
        }
    }
    fn init(_: &TestParams, _: f64) {}
    fn reset((): &mut (), _: &TestParams, _: &AudioConfig) {}
    fn process(
        (): &mut (),
        _: &TestParams,
        _: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        ctx.notes_out.push(NoteEvent::on(0, 7, 67, 0.8));
        ProcessStatus::Continue
    }
}

struct NotePortTrace {
    events: Vec<(u16, i16)>,
}
unsafe extern "C" fn collect_note_ports(
    list: *const clap_output_events,
    header: *const clap_event_header,
) -> bool {
    let type_ = unsafe { (*header).type_ };
    if matches!(
        type_,
        CLAP_EVENT_NOTE_ON | CLAP_EVENT_NOTE_OFF | CLAP_EVENT_NOTE_CHOKE | CLAP_EVENT_NOTE_END
    ) {
        let event = unsafe { &*header.cast::<clap_event_note>() };
        unsafe { &mut *(*list).ctx.cast::<NotePortTrace>() }
            .events
            .push((type_, event.port_index));
    }
    true
}

#[test]
fn emitted_note_on_keeps_author_port() {
    let mut trace = NotePortTrace {
        events: Vec::with_capacity(1),
    };
    let output = clap_output_events {
        ctx: (&raw mut trace).cast(),
        try_push: Some(collect_note_ports),
    };
    unsafe {
        let plugin =
            factory_create_plugin::<NotePortPlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(plugin_init::<NotePortPlugin>(plugin));
        assert!(plugin_activate::<NotePortPlugin>(plugin, 48_000.0, 1, 64));
        assert!(plugin_start_processing::<NotePortPlugin>(plugin));
        let status = plugin_process::<NotePortPlugin>(plugin, &event_block(ptr::null(), &output));
        plugin_stop_processing::<NotePortPlugin>(plugin);
        plugin_deactivate::<NotePortPlugin>(plugin);
        plugin_destroy::<NotePortPlugin>(plugin);
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        assert_eq!(trace.events, [(CLAP_EVENT_NOTE_ON, 0)]);
    }
}

#[test]
fn overflow_wildcard_choke_stays_unspecified() {
    unsafe extern "C" fn size(_: *const clap_input_events) -> u32 {
        8193
    }
    unsafe extern "C" fn get(_: *const clap_input_events, _: u32) -> *const clap_event_header {
        ptr::null()
    }
    let mut trace = NotePortTrace {
        events: Vec::with_capacity(1),
    };
    let input = clap_input_events {
        ctx: ptr::null_mut(),
        size: Some(size),
        get: Some(get),
    };
    let output = clap_output_events {
        ctx: (&raw mut trace).cast(),
        try_push: Some(collect_note_ports),
    };
    unsafe {
        let plugin = probe_plugin();
        let status = plugin_process::<ProbePlugin>(plugin, &event_block(&input, &output));
        destroy_probe(plugin);
        assert_eq!(status, CLAP_PROCESS_ERROR);
        assert_eq!(trace.events, [(CLAP_EVENT_NOTE_CHOKE, -1)]);
    }
}

#[test]
fn host_rejects_note_on_reports_error_and_choke() {
    unsafe extern "C" fn accept_choke_only(
        list: *const clap_output_events,
        header: *const clap_event_header,
    ) -> bool {
        let type_ = unsafe { (*header).type_ };
        if type_ == CLAP_EVENT_NOTE_ON {
            return false;
        }
        if type_ == CLAP_EVENT_NOTE_CHOKE {
            let event = unsafe { &*header.cast::<clap_event_note>() };
            if event.note_id == -1
                && event.port_index == -1
                && event.channel == -1
                && event.key == -1
            {
                unsafe { &mut *(*list).ctx.cast::<NotePortTrace>() }
                    .events
                    .push((type_, event.port_index));
            }
        }
        true
    }
    let mut trace = NotePortTrace {
        events: Vec::with_capacity(1),
    };
    let output = clap_output_events {
        ctx: (&raw mut trace).cast(),
        try_push: Some(accept_choke_only),
    };
    unsafe {
        let plugin =
            factory_create_plugin::<NotePortPlugin>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(plugin_init::<NotePortPlugin>(plugin));
        assert!(plugin_activate::<NotePortPlugin>(plugin, 48_000.0, 1, 64));
        assert!(plugin_start_processing::<NotePortPlugin>(plugin));
        let (status, heap) = counted(|| {
            plugin_process::<NotePortPlugin>(plugin, &event_block(ptr::null(), &output))
        });
        plugin_stop_processing::<NotePortPlugin>(plugin);
        plugin_deactivate::<NotePortPlugin>(plugin);
        plugin_destroy::<NotePortPlugin>(plugin);
        assert_eq!(status, CLAP_PROCESS_ERROR);
        assert_eq!(heap, 0);
        assert_eq!(trace.events, [(CLAP_EVENT_NOTE_CHOKE, -1)]);
    }
}

enum HostEv {
    Param(clap_event_param_value),
    Transport(clap_event_transport),
}

unsafe extern "C" fn mixed_size(list: *const clap_input_events) -> u32 {
    unsafe { &*(*list).ctx.cast::<Vec<HostEv>>() }.len() as u32
}

unsafe extern "C" fn mixed_get(
    list: *const clap_input_events,
    index: u32,
) -> *const clap_event_header {
    match unsafe { &(*list).ctx.cast::<Vec<HostEv>>().as_ref().unwrap()[index as usize] } {
        HostEv::Param(event) => &event.header,
        HostEv::Transport(event) => &event.header,
    }
}

#[allow(clippy::cast_precision_loss)]
fn beat_time(beats: f64) -> i64 {
    (beats * clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR as f64).round() as i64
}

#[allow(clippy::cast_precision_loss)]
fn sec_time(seconds: f64) -> i64 {
    (seconds * clap_sys::fixedpoint::CLAP_SECTIME_FACTOR as f64).round() as i64
}

fn make_transport(time: u32, beats: f64, seconds: f64, tempo: f64) -> clap_event_transport {
    clap_event_transport {
        header: clap_event_header {
            size: size_of::<clap_event_transport>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: clap_sys::events::CLAP_EVENT_TRANSPORT,
            flags: 0,
        },
        flags: CLAP_TRANSPORT_HAS_TEMPO
            | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
            | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
            | CLAP_TRANSPORT_IS_PLAYING,
        song_pos_beats: beat_time(beats),
        song_pos_seconds: sec_time(seconds),
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: 0,
        loop_end_beats: 0,
        loop_start_seconds: 0,
        loop_end_seconds: 0,
        bar_start: 0,
        bar_number: 0,
        tsig_num: 4,
        tsig_denom: 4,
    }
}

fn split_param(time: u32) -> clap_event_param_value {
    clap_event_param_value {
        header: clap_event_header {
            size: size_of::<clap_event_param_value>() as u32,
            time,
            space_id: CLAP_CORE_EVENT_SPACE_ID,
            type_: CLAP_EVENT_PARAM_VALUE,
            flags: 0,
        },
        param_id: 1,
        cookie: ptr::null_mut(),
        note_id: -1,
        port_index: -1,
        channel: -1,
        key: -1,
        value: 0.5,
    }
}

struct TransportProbe;
impl PluginLogic for TransportProbe {
    type Params = TestParams;
    type DspState = Vec<(u32, Option<f64>)>;
    fn info() -> aura_core::PluginInfo {
        StatusPlugin::info()
    }
    fn init(_: &TestParams, _: f64) -> Self::DspState {
        Vec::new()
    }
    fn reset(_: &mut Self::DspState, _: &TestParams, _: &AudioConfig) {}
    fn process(
        state: &mut Self::DspState,
        _: &TestParams,
        _: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        state.push((
            ctx.block_offset,
            ctx.transport.and_then(|t| t.position_beats),
        ));
        ProcessStatus::Continue
    }
}

fn run_transport_probe(
    events: &mut Vec<HostEv>,
    transport: &clap_event_transport,
    frames: u32,
) -> Vec<(u32, Option<f64>)> {
    let input = clap_input_events {
        ctx: (events as *mut Vec<HostEv>).cast(),
        size: Some(mixed_size),
        get: Some(mixed_get),
    };
    let block = clap_process {
        steady_time: -1,
        frames_count: frames,
        transport,
        audio_inputs: ptr::null(),
        audio_outputs: ptr::null_mut(),
        audio_inputs_count: 0,
        audio_outputs_count: 0,
        in_events: &input,
        out_events: ptr::null(),
    };
    unsafe {
        let plugin =
            factory_create_plugin::<TransportProbe>(ptr::null(), ptr::null(), c"status".as_ptr());
        assert!(plugin_init::<TransportProbe>(plugin));
        assert!(plugin_activate::<TransportProbe>(
            plugin, 48_000.0, 1, frames
        ));
        assert!(plugin_start_processing::<TransportProbe>(plugin));
        let status = plugin_process::<TransportProbe>(plugin, &block);
        let seen = Instance::<TransportProbe>::from_plugin(plugin)
            .unwrap()
            .state
            .take()
            .unwrap();
        plugin_stop_processing::<TransportProbe>(plugin);
        plugin_deactivate::<TransportProbe>(plugin);
        plugin_destroy::<TransportProbe>(plugin);
        assert_eq!(status, CLAP_PROCESS_CONTINUE);
        seen
    }
}

#[test]
fn segment_transport_advances_with_splits() {
    let mut events = vec![
        HostEv::Param(split_param(37)),
        HostEv::Param(split_param(91)),
    ];
    let transport = make_transport(0, 8.0, 4.0, 120.0);
    let seen = run_transport_probe(&mut events, &transport, 128);
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].0, 0);
    assert_eq!(seen[1].0, 37);
    assert_eq!(seen[2].0, 91);
    let beats: Vec<f64> = seen.iter().map(|(_, b)| b.unwrap()).collect();
    assert!((beats[0] - 8.0).abs() < 1e-9);
    assert!((beats[1] - 8.001_541_666_666_667).abs() < 1e-9);
    assert!((beats[2] - 8.003_791_666_666_667).abs() < 1e-9);
}

#[test]
fn timed_transport_event_resets_segment_origin() {
    let mut events = vec![
        HostEv::Param(split_param(64)),
        HostEv::Transport(make_transport(64, 16.0, 8.0, 120.0)),
    ];
    let transport = make_transport(0, 8.0, 4.0, 120.0);
    let seen = run_transport_probe(&mut events, &transport, 128);
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0, 0);
    assert_eq!(seen[1].0, 64);
    assert!((seen[0].1.unwrap() - 8.0).abs() < 1e-9);
    assert!((seen[1].1.unwrap() - 16.0).abs() < 1e-9);
}

struct RescanHost {
    process_requests: AtomicU32,
    callbacks: AtomicU32,
    rescans: AtomicU32,
    output: Vec<u16>,
}

unsafe extern "C" fn rescan_host_callback(host: *const clap_host) {
    unsafe { &*(*host).host_data.cast::<RescanHost>() }
        .callbacks
        .fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn rescan_host_rescan(host: *const clap_host, flags: u32) {
    assert_eq!(flags, CLAP_PARAM_RESCAN_VALUES);
    unsafe { &*(*host).host_data.cast::<RescanHost>() }
        .rescans
        .fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn rescan_host_extension(
    _: *const clap_host,
    id: *const c_char,
) -> *const c_void {
    static PARAMS: clap_host_params = clap_host_params {
        rescan: Some(rescan_host_rescan),
        clear: None,
        request_flush: None,
    };
    if unsafe { CStr::from_ptr(id) } == CLAP_EXT_PARAMS {
        (&raw const PARAMS).cast()
    } else {
        ptr::null()
    }
}

unsafe extern "C" fn collect_event_types(
    list: *const clap_output_events,
    header: *const clap_event_header,
) -> bool {
    unsafe { &mut *(*list).ctx.cast::<RescanHost>() }
        .output
        .push(unsafe { (*header).type_ });
    true
}

struct RescanPlugin;
impl PluginLogic for RescanPlugin {
    type Params = TestParams;
    type DspState = ();
    fn info() -> aura_core::PluginInfo {
        StatusPlugin::info()
    }
    fn init(_: &TestParams, _: f64) {}
    fn reset((): &mut (), _: &TestParams, _: &AudioConfig) {}
    fn process(
        (): &mut (),
        _: &TestParams,
        _: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        ctx.request_param_rescan();
        ProcessStatus::Continue
    }
}

fn with_rescan_plugin(test: impl FnOnce(*const clap_plugin, &mut RescanHost)) {
    let mut host_state = RescanHost {
        process_requests: AtomicU32::new(0),
        callbacks: AtomicU32::new(0),
        rescans: AtomicU32::new(0),
        output: Vec::new(),
    };
    let host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: (&raw mut host_state).cast(),
        name: c"Test".as_ptr(),
        vendor: c"Test".as_ptr(),
        url: c"".as_ptr(),
        version: c"1".as_ptr(),
        get_extension: Some(rescan_host_extension),
        request_restart: None,
        request_process: Some(rescan_host_process),
        request_callback: Some(rescan_host_callback),
    };
    unsafe {
        let plugin = factory_create_plugin::<RescanPlugin>(ptr::null(), &host, c"status".as_ptr());
        assert!(plugin_init::<RescanPlugin>(plugin));
        assert!(plugin_activate::<RescanPlugin>(plugin, 48_000.0, 1, 64));
        assert!(plugin_start_processing::<RescanPlugin>(plugin));
        test(plugin, &mut host_state);
        plugin_stop_processing::<RescanPlugin>(plugin);
        plugin_deactivate::<RescanPlugin>(plugin);
        plugin_destroy::<RescanPlugin>(plugin);
    }
}

#[test]
fn process_param_rescan_invalidates_host_without_automation() {
    with_rescan_plugin(|plugin, host| {
        let output = clap_output_events {
            ctx: (host as *mut RescanHost).cast(),
            try_push: Some(collect_event_types),
        };
        unsafe {
            let status = plugin_process::<RescanPlugin>(plugin, &event_block(ptr::null(), &output));
            assert_eq!(status, CLAP_PROCESS_CONTINUE);
            assert_eq!(host.callbacks.load(Ordering::Relaxed), 1);
            assert_eq!(host.rescans.load(Ordering::Relaxed), 0);
            plugin_on_main_thread::<RescanPlugin>(plugin);
            assert_eq!(host.rescans.load(Ordering::Relaxed), 1);
        }
        assert_eq!(host.output, [] as [u16; 0]);
    });
}

#[test]
fn editor_param_rescan_invalidates_host_without_automation() {
    with_rescan_plugin(|plugin, host| {
        let inst = unsafe { Instance::<RescanPlugin>::from_plugin(plugin) }.unwrap();
        let bridge = ClapBridge {
            params: inst.params.clone(),
            events: Arc::clone(&inst.param_events),
            host: inst.host,
            host_scale: Arc::clone(&inst.host_scale),
            param_rescan_dirty: Arc::clone(&inst.param_rescan_dirty),
        };
        bridge.request_param_rescan();
        assert_eq!(host.callbacks.load(Ordering::Relaxed), 1);
        assert_eq!(host.rescans.load(Ordering::Relaxed), 0);
        unsafe { plugin_on_main_thread::<RescanPlugin>(plugin) };
        assert_eq!(host.rescans.load(Ordering::Relaxed), 1);
        assert!(!inst.param_events.has_pending());
    });
}

#[test]
fn ordered_editor_edit_notifies_payload_without_reading_or_writing_mirror() {
    with_rescan_plugin(|plugin, _| {
        let inst = unsafe { Instance::<RescanPlugin>::from_plugin(plugin) }.unwrap();
        let bridge = ClapBridge {
            params: inst.params.clone(),
            events: Arc::clone(&inst.param_events),
            host: inst.host,
            host_scale: Arc::clone(&inst.host_scale),
            param_rescan_dirty: Arc::clone(&inst.param_rescan_dirty),
        };
        bridge.notify_param_edit(1, 0.75);
        let mut events = Vec::new();
        inst.param_events.drain_with(|event| {
            events.push(event);
            true
        });
        assert_eq!(events, [ParamEvent::Value { id: 1, plain: 0.75 }]);
        assert_eq!(bridge.params.get_plain(1), Some(0.0));
    });
}

unsafe extern "C" fn rescan_host_process(host: *const clap_host) {
    unsafe { &*(*host).host_data.cast::<RescanHost>() }
        .process_requests
        .fetch_add(1, Ordering::Relaxed);
}

#[test]
fn editor_events_and_ordered_commands_request_processing() {
    with_rescan_plugin(|plugin, host| {
        let inst = unsafe { Instance::<RescanPlugin>::from_plugin(plugin) }.unwrap();
        let bridge = ClapBridge {
            params: inst.params.clone(),
            events: Arc::clone(&inst.param_events),
            host: inst.host,
            host_scale: Arc::clone(&inst.host_scale),
            param_rescan_dirty: Arc::clone(&inst.param_rescan_dirty),
        };
        for action in 0..5 {
            let before = host.process_requests.load(Ordering::Relaxed);
            match action {
                0 => bridge.begin_edit(1),
                1 => bridge.set_param(1, 0.25),
                2 => bridge.notify_param_edit(1, 0.75),
                3 => bridge.end_edit(1),
                _ => bridge.request_param_rescan(),
            }
            assert!(
                host.process_requests.load(Ordering::Relaxed) > before,
                "editor action {action} did not request processing"
            );
        }
    });
}
