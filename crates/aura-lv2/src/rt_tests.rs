use super::*;
use aura_core::ProcessStatus;
use aura_params::{
    __private::Sealed, FloatParam, ParamInfo, ParamRange, ParamUnit, ParamValueKind,
    SmoothingStyle, format_param_value, parse_param_value,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAllocator;
thread_local! {
    static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNT.with(|c| {
            if let Some((a, d)) = c.get() {
                c.set(Some((a + 1, d)));
            }
        });
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        COUNT.with(|c| {
            if let Some((a, d)) = c.get() {
                c.set(Some((a, d + 1)));
            }
        });
        unsafe { System.dealloc(p, layout) }
    }
}
struct TestParams {
    gain: FloatParam,
}

impl Default for TestParams {
    fn default() -> Self {
        let info = ParamInfo {
            id: 0,
            name: "Gain",
            short_name: "",
            group: "",
            range: ParamRange::Linear { min: 0.0, max: 1.0 },
            default_plain: 0.0,
            unit: ParamUnit::None,
            flags: aura_params::ParamFlags::AUTOMATABLE,
            kind: ParamValueKind::Float,
            midi_map: None,
            midi_channel: None,
        };
        Self {
            gain: FloatParam::new(info, SmoothingStyle::None),
        }
    }
}

impl Sealed for TestParams {}

impl Params for TestParams {
    fn param_infos(&self) -> Vec<ParamInfo> {
        vec![self.gain.info]
    }
    fn count(&self) -> usize {
        1
    }
    fn get_normalized(&self, id: u32) -> Option<f64> {
        (id == 0).then(|| self.gain.info.range.normalize(self.gain.raw_target()))
    }
    fn set_normalized(&self, id: u32, value: f64) {
        if id == 0 {
            self.gain.set_value(self.gain.info.range.denormalize(value));
        }
    }
    fn get_plain(&self, id: u32) -> Option<f64> {
        (id == 0).then(|| self.gain.raw_target())
    }
    fn set_plain(&self, id: u32, value: f64) {
        if id == 0 {
            self.gain.set_value(value);
        }
    }
    fn format_value(&self, id: u32, value: f64) -> Option<String> {
        (id == 0).then(|| format_param_value(&self.gain.info, value))
    }
    fn parse_value(&self, id: u32, text: &str) -> Option<f64> {
        (id == 0)
            .then(|| parse_param_value(&self.gain.info, text))
            .flatten()
    }
    fn snap_smoothers(&self) {
        self.gain.smoother.snap(self.gain.raw_target());
    }
    fn set_sample_rate(&self, sample_rate: f64) {
        self.gain.smoother.set_sample_rate(sample_rate);
    }
    fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
        (vec![0], vec![self.gain.raw_target()])
    }
    fn restore_values(&self, values: &[(u32, f64)]) {
        for &(id, v) in values {
            self.set_plain(id, v);
        }
    }
}

struct Echo;
impl PluginLogic for Echo {
    type Params = TestParams;
    type DspState = (usize, usize);
    fn info() -> PluginInfo {
        let mut info = PluginInfo::new("RT", "LX", "1", "rt-test");
        info.accepts_midi_in = true;
        info.emits_midi = true;
        info
    }
    fn init(_: &TestParams, _: f64) -> Self::DspState {
        (0, 0)
    }
    fn reset(_: &mut Self::DspState, _: &TestParams, _: &AudioConfig) {}
    fn process(
        state: &mut Self::DspState,
        params: &TestParams,
        buffer: &mut AudioBuffer<'_, f32>,
        ctx: &mut ProcessContext,
    ) -> ProcessStatus {
        state.0 += buffer.num_samples();
        state.1 = state.1.max(buffer.num_samples());
        for ch in 0..buffer.num_outputs() {
            for i in 0..buffer.num_samples() {
                let value = buffer.input(ch)[i] + params.get_plain(0).unwrap() as f32;
                buffer.output(ch)[i] = value;
            }
        }
        for event in ctx.midi.iter() {
            ctx.midi_out.push(event.sample_offset, event.message);
        }
        ProcessStatus::Continue
    }
}

#[test]
fn oversized_run_preserves_audio_midi_without_allocating_or_deallocating() {
    oversized_run(false);
}

#[test]
fn shared_midi_sequence_preserves_events_across_oversized_block_without_heap() {
    oversized_run(true);
}

fn oversized_run(shared_sequence: bool) {
    unsafe {
        let handle = instantiate::<Echo>(ptr::null(), 48000.0, ptr::null(), ptr::null());
        activate::<Echo>(handle);
        let n = 17001;
        let mut input: Vec<f32> = (0..n).map(|i| i as f32).collect();
        let mut out0 = vec![-1.0f32; n];
        let mut out1 = vec![-1.0f32; n];
        let mut gain = 0.5f32;
        let mut input_seq = vec![0u64; 128];
        let mut output_seq = vec![0u64; 128];
        let offsets = [0, 8191, 8192, 16384, 17000];
        let seq = input_seq.as_mut_ptr().cast::<LV2_Atom_Sequence>();
        (*seq).atom.type_ = 2;
        (*seq).atom.size = (8 + offsets.len() * 24) as u32;
        for (i, offset) in offsets.iter().enumerate() {
            let ev = input_seq
                .as_mut_ptr()
                .cast::<u8>()
                .add(16 + i * 24)
                .cast::<LV2_Atom_Event>();
            (*ev).time.frames = *offset;
            (*ev).body.type_ = 1;
            (*ev).body.size = 3;
            ptr::copy_nonoverlapping([0x90, 60, 100].as_ptr(), ev.cast::<u8>().add(16), 3);
        }
        (*output_seq.as_mut_ptr().cast::<LV2_Atom_Sequence>())
            .atom
            .size = 1016;
        let output_ptr = if shared_sequence {
            input_seq.as_mut_ptr()
        } else {
            output_seq.as_mut_ptr()
        };
        connect_port::<Echo>(handle, 0, input.as_mut_ptr().cast());
        connect_port::<Echo>(handle, 2, out0.as_mut_ptr().cast());
        connect_port::<Echo>(handle, 3, out1.as_mut_ptr().cast());
        connect_port::<Echo>(handle, 4, (&raw mut gain).cast());
        connect_port::<Echo>(handle, 5, input_seq.as_mut_ptr().cast());
        connect_port::<Echo>(handle, 6, output_ptr.cast());
        let inst = Instance::<Echo>::from_handle(handle).unwrap();
        inst.midi_event_type = 1;
        inst.sequence_type = 2;
        COUNT.with(|c| c.set(Some((0, 0))));
        run::<Echo>(handle, n as u32);
        let counts = COUNT.with(|c| c.replace(None)).unwrap();
        assert_eq!(counts, (0, 0), "complete LV2 run must avoid heap activity");
        let inst = Instance::<Echo>::from_handle(handle).unwrap();
        assert_eq!(inst.state.unwrap().0, n);
        assert!(inst.state.unwrap().1 <= 8192);
        for i in 0..n {
            assert_eq!(out0[i], input[i] + 0.5);
            assert_eq!(out1[i], 0.5);
        }
        let seq = &*output_ptr.cast::<LV2_Atom_Sequence>();
        assert_eq!(seq.atom.type_, 2);
        assert_eq!(seq.atom.size, 128);
        for (i, offset) in offsets.iter().enumerate() {
            let ev = &*output_ptr
                .cast::<u8>()
                .add(16 + i * 24)
                .cast::<LV2_Atom_Event>();
            assert_eq!(ev.time.frames, *offset);
        }
        // Host resets output capacity each cycle; empty input must clear old events.
        (*output_ptr.cast::<LV2_Atom_Sequence>()).atom.size = 1016;
        (*input_seq.as_mut_ptr().cast::<LV2_Atom_Sequence>())
            .atom
            .size = 8;
        COUNT.with(|c| c.set(Some((0, 0))));
        run::<Echo>(handle, 64);
        let counts = COUNT.with(|c| c.replace(None)).unwrap();
        assert_eq!(counts, (0, 0));
        assert_eq!((*output_ptr.cast::<LV2_Atom_Sequence>()).atom.size, 8);
        cleanup::<Echo>(handle);
    }
}

fn run_echo_midi(count: usize, host_capacity: u32) -> (Vec<u64>, (usize, usize)) {
    unsafe {
        let handle = instantiate::<Echo>(ptr::null(), 48000.0, ptr::null(), ptr::null());
        activate::<Echo>(handle);
        let mut outputs = [[0.0f32; 16]; 2];
        let mut input_seq = vec![0u64; 2 + count * 3];
        let mut output_seq = vec![0u64; 1024];
        let seq = input_seq.as_mut_ptr().cast::<LV2_Atom_Sequence>();
        (*seq).atom.type_ = 2;
        (*seq).atom.size = (8 + count * 24) as u32;
        for i in 0..count {
            let ev = input_seq
                .as_mut_ptr()
                .cast::<u8>()
                .add(16 + i * 24)
                .cast::<LV2_Atom_Event>();
            (*ev).time.frames = 0;
            (*ev).body.type_ = 1;
            (*ev).body.size = 3;
            ptr::copy_nonoverlapping([0x90, 60, 100].as_ptr(), ev.cast::<u8>().add(16), 3);
        }
        (*output_seq.as_mut_ptr().cast::<LV2_Atom_Sequence>())
            .atom
            .size = host_capacity;
        connect_port::<Echo>(handle, 2, outputs[0].as_mut_ptr().cast());
        connect_port::<Echo>(handle, 3, outputs[1].as_mut_ptr().cast());
        connect_port::<Echo>(handle, 5, input_seq.as_mut_ptr().cast());
        connect_port::<Echo>(handle, 6, output_seq.as_mut_ptr().cast());
        let inst = Instance::<Echo>::from_handle(handle).unwrap();
        inst.midi_event_type = 1;
        inst.sequence_type = 2;
        COUNT.with(|c| c.set(Some((0, 0))));
        run::<Echo>(handle, 16);
        let counts = COUNT.with(|c| c.replace(None)).unwrap();
        cleanup::<Echo>(handle);
        (output_seq, counts)
    }
}

#[test]
fn dense_midi_echo_forwards_three_hundred_notes_without_heap() {
    let (output_seq, counts) = run_echo_midi(300, 8184);
    assert_eq!(counts, (0, 0));
    assert_eq!(
        unsafe { (*output_seq.as_ptr().cast::<LV2_Atom_Sequence>()).atom.size },
        8 + 300 * 24
    );
    for i in 0..300 {
        let bytes = unsafe {
            std::slice::from_raw_parts(output_seq.as_ptr().cast::<u8>().add(32 + i * 24), 3)
        };
        assert_eq!(bytes, [0x90, 60, 100]);
    }
}

#[test]
fn event_overflow_replaces_partial_notes_with_all_sound_and_notes_off() {
    let (output_seq, counts) = run_echo_midi(4097, 8184);
    assert_eq!(counts, (0, 0));
    assert_eq!(
        unsafe { (*output_seq.as_ptr().cast::<LV2_Atom_Sequence>()).atom.size },
        776
    );
    for ch in 0..16 {
        for (j, cc) in [120, 123].iter().enumerate() {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    output_seq.as_ptr().cast::<u8>().add(32 + (ch * 2 + j) * 24),
                    3,
                )
            };
            assert_eq!(bytes, [0xB0 | ch as u8, *cc, 0]);
        }
    }
}
