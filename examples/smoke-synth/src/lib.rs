//! Polyphonic smoke synth — proves `NoteVoiceTable` + per-note expressions /
//! `PARAM_MOD` + `NOTE_END`, plus MIDI fallback + `aura-dsp` (Oscillator + Adsr).
//!
//! 8 voices. Headless: hosts show their generic parameter UI.
//!
//! ```bash
//! cargo run -p cargo-aura -- install --clap --release -plug smoke-synth
//! ```

use aura::dsp::envelope::Adsr;
use aura::dsp::oscillator::{Oscillator, Waveform};
use aura::dsp::panning::{PanLaw, pan_mono};
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

const ATTACK: f32 = 0.005;
const DECAY: f32 = 0.05;
const SUSTAIN: f32 = 0.8;
const RELEASE: f32 = 0.1;
const MAX_VOICES: usize = 8;

#[derive(Params)]
pub struct SynthParams {
    #[param(
        id = 1,
        name = "Gain",
        range = "linear(-24, 24)",
        default = 0.0,
        unit = "db",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub gain: FloatParam,

    #[param(
        id = 2,
        name = "Pan",
        range = "linear(-1, 1)",
        default = 0.0,
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub pan: FloatParam,
}

pub struct SmokeSynth;

struct VoiceDsp {
    osc_sine: Oscillator,
    osc_saw: Oscillator,
    env: Adsr,
    gain_mod: f64,
    gain_plain: Option<f64>,
    pan_mod: f64,
    pan_plain: Option<f64>,
}

pub struct DspState {
    table: NoteVoiceTable,
    voices: Vec<VoiceDsp>,
    inbound: NoteBuffer,
    splits: Vec<u32>,
    chunk: NoteBuffer,
    sr: f32,
    was_playing: bool,
}

fn make_osc(wave: Waveform, freq: f32, sample_rate: f32) -> Oscillator {
    Oscillator::from_host(wave, freq, sample_rate)
}

fn make_env(sample_rate: f32) -> Adsr {
    Adsr::from_host(ATTACK, DECAY, SUSTAIN, RELEASE, sample_rate)
}

fn make_voice_dsp(sr: f32) -> VoiceDsp {
    VoiceDsp {
        osc_sine: make_osc(Waveform::Sine, 440.0, sr),
        osc_saw: make_osc(Waveform::Saw, 440.0, sr),
        env: make_env(sr),
        gain_mod: 0.0,
        gain_plain: None,
        pan_mod: 0.0,
        pan_plain: None,
    }
}

impl PluginLogic for SmokeSynth {
    type Params = SynthParams;
    type DspState = DspState;

    fn info() -> PluginInfo {
        let mut info = PluginInfo::new(
            "AURA Smoke Synth 8v",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "smoke-synth",
        );
        info.clap_id = "com.lx-audiolabs.aura.smoke-synth";
        info.vst3_id = "com.lx-audiolabs.aura.smoke-synth";
        info.lv2_uri = "https://lx-audiolabs.dev/lv2/smoke-synth";
        info.category = PluginCategory::Instrument;
        info.accepts_midi_in = true;
        info.midi_input_dialect = aura::MidiDialect::Clap;
        info.voice_count = u32::try_from(MAX_VOICES).expect("MAX_VOICES fits in u32");
        info.voice_capacity = u32::try_from(MAX_VOICES).expect("MAX_VOICES fits in u32");
        info
    }

    fn note_names() -> &'static [NoteNameEntry] {
        const NAMES: &[NoteNameEntry] = &[
            NoteNameEntry {
                port: 0,
                channel: -1,
                key: 60,
                name: "C4",
            },
            NoteNameEntry {
                port: 0,
                channel: -1,
                key: 69,
                name: "A4",
            },
            NoteNameEntry {
                port: 0,
                channel: -1,
                key: 72,
                name: "C5",
            },
        ];
        NAMES
    }

    fn bus_layouts() -> Vec<BusLayout> {
        vec![
            BusLayout::output_only(ChannelConfig::Stereo),
            BusLayout::output_only(ChannelConfig::Mono),
        ]
    }

    fn init(_params: &Self::Params, sample_rate: f64) -> Self::DspState {
        #[allow(clippy::cast_possible_truncation)]
        let sr = sample_rate as f32;
        let mut inbound = NoteBuffer::new();
        inbound.reserve(64);
        let splits = Vec::with_capacity(16);
        let mut chunk = NoteBuffer::new();
        chunk.reserve(16);
        DspState {
            table: NoteVoiceTable::new(MAX_VOICES),
            voices: (0..MAX_VOICES).map(|_| make_voice_dsp(sr)).collect(),
            inbound,
            splits,
            chunk,
            sr,
            was_playing: false,
        }
    }

    fn reset(state: &mut Self::DspState, _params: &Self::Params, config: &AudioConfig) {
        #[allow(clippy::cast_possible_truncation)]
        let sr = config.sample_rate as f32;
        state.sr = sr;
        for v in &mut state.voices {
            *v = make_voice_dsp(sr);
        }
        release_all(state, 0);
        state.was_playing = false;
    }

    fn web_device_panel() -> Option<WebDevicePanel> {
        Some(WebDevicePanel {
            uri: "/index.html",
            width_at_176: 120,
        })
    }

    #[allow(clippy::too_many_lines)]
    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        context: &mut ProcessContext,
    ) -> ProcessStatus {
        let playing = context.transport.is_some_and(|t| t.playing);
        if state.was_playing && !playing {
            release_all(state, 0);
        }
        state.was_playing = playing;

        let n = buffer.num_samples();
        #[allow(clippy::cast_possible_truncation)]
        let frames = n as u32;
        if context.notes.is_empty() {
            state.inbound.clear();
            append_midi_as_notes(&mut state.inbound, &context.midi);
            note_split_points_into(&mut state.splits, frames, &state.inbound);
        } else {
            note_split_points_into(&mut state.splits, frames, &context.notes);
        }
        let splits = std::mem::take(&mut state.splits);
        let inbound = std::mem::take(&mut state.inbound);
        let use_midi = context.notes.is_empty();

        for c in 0..buffer.num_outputs() {
            buffer.output(c).fill(0.0);
        }

        for window in splits.windows(2) {
            let from = window[0];
            let to = window[1];
            if use_midi {
                ingest_at(state, &inbound, from);
            } else {
                ingest_at(state, &context.notes, from);
            }
            #[allow(clippy::cast_possible_truncation)]
            render_range(state, params, buffer, from as usize, to as usize);
        }

        state.splits = splits;
        state.inbound = inbound;

        #[allow(clippy::cast_possible_truncation)]
        let end_at = n.saturating_sub(1) as u32;
        for (i, voice) in state.voices.iter().enumerate() {
            if !voice.env.is_active() {
                state.table.mark_silent(i, end_at);
            }
        }
        state.table.flush_ends(&mut context.notes_out);
        ProcessStatus::Continue
    }
}

fn find_slot(table: &NoteVoiceTable, ev: NoteEvent) -> Option<usize> {
    table
        .voices()
        .iter()
        .position(|v| v.is_occupied() && ev.matches_voice(v.note_id, v.key))
}

fn release_matching(state: &mut DspState, ev: NoteEvent) {
    for i in 0..MAX_VOICES {
        let tv = state.table.voices()[i];
        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {
            state.voices[i].env.gate_off();
        }
    }
}

fn release_all(state: &mut DspState, sample_offset: u32) {
    for v in &mut state.voices {
        v.env.gate_off();
    }
    state.table.mark_all_silent(sample_offset);
}

fn ingest(state: &mut DspState, notes: &NoteBuffer) {
    for ev in notes.iter() {
        if matches!(ev.kind, NoteEventKind::Off { .. } | NoteEventKind::Choke) {
            release_matching(state, ev);
        }
    }
    state.table.apply(notes);
    // On first (alloc + reset), then mods. Bitwig Voice Stack often sends
    // PARAM_MOD in the same block *before* NOTE_ON; applying On last would
    // wipe gain_mod.
    for ev in notes.iter() {
        if let NoteEventKind::On { velocity } = ev.kind
            && let Some(i) = find_slot(&state.table, ev)
        {
            let tv = state.table.voices()[i];
            start_voice(
                &mut state.voices[i],
                tv.key,
                tv.tuning,
                clap_unit(velocity),
                state.sr,
            );
        }
    }
    for ev in notes.iter() {
        match ev.kind {
            NoteEventKind::ParamMod { param_id, amount } => {
                if param_id == 1 {
                    for (i, tv) in state.table.voices().iter().enumerate() {
                        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {
                            state.voices[i].gain_mod = amount;
                        }
                    }
                } else if param_id == 2 {
                    for (i, tv) in state.table.voices().iter().enumerate() {
                        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {
                            state.voices[i].pan_mod = amount;
                        }
                    }
                }
            }
            NoteEventKind::ParamValue { param_id, plain } => {
                if param_id == 1 {
                    for (i, tv) in state.table.voices().iter().enumerate() {
                        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {
                            state.voices[i].gain_plain = Some(plain);
                        }
                    }
                } else if param_id == 2 {
                    for (i, tv) in state.table.voices().iter().enumerate() {
                        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {
                            state.voices[i].pan_plain = Some(plain);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn ingest_at(state: &mut DspState, notes: &NoteBuffer, time: u32) {
    state.chunk.clear();
    for ev in notes.iter() {
        if ev.sample_offset == time {
            state.chunk.push(ev);
        }
    }
    if state.chunk.is_empty() {
        return;
    }
    let chunk = std::mem::take(&mut state.chunk);
    ingest(state, &chunk);
    state.chunk = chunk;
}

fn clap_unit(v: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    if v > 1.0 {
        (v / 127.0).clamp(0.0, 1.0) as f32
    } else {
        v.clamp(0.0, 1.0) as f32
    }
}

fn start_voice(v: &mut VoiceDsp, key: i16, tuning: f32, _velocity: f32, sr: f32) {
    retune(v, key, tuning, sr);
    v.env = make_env(sr);
    v.env.gate_on();
    v.gain_mod = 0.0;
    v.gain_plain = None;
    v.pan_mod = 0.0;
    v.pan_plain = None;
}

fn retune(v: &mut VoiceDsp, key: i16, tuning_semis: f32, _sr: f32) {
    let key = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key) * 2.0f32.powf(tuning_semis / 12.0);
    let _ = v.osc_sine.set_frequency(hz);
    let _ = v.osc_saw.set_frequency(hz);
}

fn render_range(
    state: &mut DspState,
    params: &SynthParams,
    buffer: &mut AudioBuffer<'_, f32>,
    from: usize,
    to: usize,
) {
    if from >= to {
        return;
    }
    let outs = buffer.num_outputs();
    let knob = params.gain.raw_target();
    let sounding = state
        .voices
        .iter()
        .filter(|v| v.env.is_active())
        .count()
        .max(1);
    #[allow(clippy::cast_precision_loss)]
    let stack_norm = 1.0 / sounding as f32;

    for i in 0..MAX_VOICES {
        let tv = state.table.voices()[i];
        let vd = &mut state.voices[i];
        if !tv.is_occupied() && !vd.env.is_active() {
            continue;
        }
        if tv.is_occupied() {
            retune(vd, tv.key, tv.tuning, state.sr);
        }
        let gain_plain = vd.gain_plain.unwrap_or(knob);
        // Bitwig Voice Stack often sends PARAM_MOD in 0..1. |amount|>1
        // is already dB (CLAP spec). Gain range is linear(-24, 24).
        let mod_db = if vd.gain_mod.abs() <= 1.0 {
            vd.gain_mod * 48.0
        } else {
            vd.gain_mod
        };
        #[allow(clippy::cast_possible_truncation)]
        let gain_db = (gain_plain + mod_db) as f32;
        let vel = if tv.is_occupied() { tv.velocity } else { 1.0 };
        let volume = if tv.is_occupied() { tv.volume } else { 1.0 };
        let pressure = if tv.is_occupied() { tv.pressure } else { 1.0 };
        let mix = if tv.is_occupied() {
            tv.brightness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lin = 10.0f32.powf(gain_db / 20.0)
            * vel.clamp(0.0, 1.0)
            * volume.clamp(0.0, 4.0)
            * pressure.clamp(0.0, 1.0)
            * stack_norm;
        let pan_plain = vd.pan_plain.unwrap_or(params.pan.raw_target());
        #[allow(clippy::cast_possible_truncation)]
        let pan = (pan_plain + vd.pan_mod).clamp(-1.0, 1.0) as f32;

        for s in from..to {
            let sine = vd.osc_sine.next_sample();
            let saw = vd.osc_saw.next_sample();
            let sample = (sine * (1.0 - mix) + saw * mix) * vd.env.next_value() * lin;
            if outs >= 2 {
                let (l, r) = pan_mono(sample, pan, PanLaw::EqualPower);
                buffer.output(0)[s] += l;
                buffer.output(1)[s] += r;
            } else {
                buffer.output(0)[s] += sample;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev_on(id: i32, key: i16, vel: f64) -> NoteEvent {
        NoteEvent::on(0, id, key, vel)
    }

    fn ev_expr(id: i32, key: i16, kind: NoteExpression, value: f64) -> NoteEvent {
        NoteEvent {
            sample_offset: 1,
            note_id: id,
            port_index: 0,
            channel: 0,
            key,
            kind: NoteEventKind::Expression { id: kind, value },
        }
    }

    #[test]
    fn two_voices_keep_independent_tuning() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();
        notes.push(ev_on(1, 60, 0.8));
        notes.push(ev_on(2, 64, 0.5));
        notes.push(ev_expr(1, 60, NoteExpression::Tuning, 12.0));
        ingest(&mut state, &notes);
        assert_eq!(state.table.occupied_count(), 2);
        assert!((state.table.voices()[0].tuning - 12.0).abs() < 1e-6);
        assert!(state.table.voices()[1].tuning.abs() < 1e-6);
        let expect = midi_note_to_freq(60) * 2.0;
        assert!((state.voices[0].osc_sine.frequency() - expect).abs() < 0.05);
        notes.clear();
        notes.push(NoteEvent {
            sample_offset: 2,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::ParamMod {
                param_id: 1,
                amount: 6.0,
            },
        });
        notes.push(NoteEvent {
            sample_offset: 2,
            note_id: 99,
            port_index: 0,
            channel: 0,
            key: 72,
            kind: NoteEventKind::ParamMod {
                param_id: 1,
                amount: -12.0,
            },
        });
        ingest(&mut state, &notes);
        assert!((state.voices[0].gain_mod - 6.0).abs() < 1e-12);
        assert!(state.voices[1].gain_mod.abs() < 1e-12);
    }

    /// Voice Stack (4x same key, different note ids) must receive independent
    /// per-note Pan `PARAM_MOD` amounts. Pan is a much better Voice-Stack test
    /// than gain because the dynamic `stack_norm` keeps the overall level constant.
    #[test]
    fn voice_stack_pan_spread_is_independent() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();

        // Four stacked notes of the same key, each with a different pan position.
        let amounts = [-1.0, -0.33, 0.33, 1.0];
        for (i, &amount) in amounts.iter().enumerate() {
            let id = i32::try_from(i).unwrap() + 1;
            notes.push(ev_on(id, 60, 0.8));
            notes.push(NoteEvent {
                sample_offset: 0,
                note_id: id,
                port_index: 0,
                channel: 0,
                key: 60,
                kind: NoteEventKind::ParamMod {
                    param_id: 2,
                    amount,
                },
            });
        }
        ingest(&mut state, &notes);

        assert_eq!(state.table.occupied_count(), 4);
        for (i, &amount) in amounts.iter().enumerate() {
            assert!(
                (state.voices[i].pan_mod - amount).abs() < 1e-12,
                "voice {i} pan_mod should be {amount}, got {}",
                state.voices[i].pan_mod
            );
        }
    }

    /// `PARAM_MOD` for Pan that arrives *before* the matching `NOTE_ON` in the same
    /// block must still reach the freshly allocated voice.
    #[test]
    fn param_mod_pan_before_note_on_reaches_voice() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();

        // Pan modulation first, then the note-on for the same note_id/key.
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 7,
            port_index: 0,
            channel: 0,
            key: 64,
            kind: NoteEventKind::ParamMod {
                param_id: 2,
                amount: 0.75,
            },
        });
        notes.push(ev_on(7, 64, 0.8));
        ingest(&mut state, &notes);

        assert_eq!(state.table.occupied_count(), 1);
        assert!(
            (state.voices[0].pan_mod - 0.75).abs() < 1e-12,
            "pan_mod should be 0.75, got {}",
            state.voices[0].pan_mod
        );
    }

    /// Render one block and return the peak absolute sample value per channel.
    fn render_peaks(state: &mut DspState, params: &SynthParams, frames: usize) -> (f32, f32) {
        let channels = 2usize;
        let in_buf = vec![vec![0.0f32; frames]; channels];
        let mut out_buf = in_buf.clone();
        let in_refs: Vec<&[f32]> = in_buf.iter().map(Vec::as_slice).collect();
        let mut out_refs: Vec<&mut [f32]> = out_buf.iter_mut().map(Vec::as_mut_slice).collect();
        let mut buffer = AudioBuffer::from_slices_checked(&in_refs, &mut out_refs, frames);
        let mut ctx = ProcessContext::new(44_100.0, frames);
        let status = SmokeSynth::process(state, params, &mut buffer, &mut ctx);
        assert!(
            matches!(
                status,
                ProcessStatus::Continue | ProcessStatus::TailFinished
            ),
            "process returned Error"
        );
        let peak_l = out_buf[0].iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        let peak_r = out_buf[1].iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        (peak_l, peak_r)
    }

    /// Voice Stack spread on Pan must move voices to different stereo positions.
    /// This is much more audible than gain spread because `stack_norm` keeps the
    /// overall level constant.
    #[test]
    fn voice_stack_pan_spread_is_audible() {
        let params = SynthParams::default();
        let frames = 256;

        // Hard-panned left.
        let mut state_left = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();
        notes.push(ev_on(1, 60, 0.8));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::ParamMod {
                param_id: 2,
                amount: -1.0,
            },
        });
        ingest(&mut state_left, &notes);
        let (peak_l, peak_r) = render_peaks(&mut state_left, &params, frames);
        assert!(peak_l > 1e-3, "left-panned voice should be audible on left");
        assert!(
            peak_r < peak_l * 0.1,
            "left-panned voice should be quiet on right"
        );

        // Hard-panned right.
        let mut state_right = SmokeSynth::init(&params, 44_100.0);
        notes.clear();
        notes.push(ev_on(1, 60, 0.8));
        notes.push(NoteEvent {
            sample_offset: 0,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::ParamMod {
                param_id: 2,
                amount: 1.0,
            },
        });
        ingest(&mut state_right, &notes);
        let (peak_l, peak_r) = render_peaks(&mut state_right, &params, frames);
        assert!(
            peak_r > 1e-3,
            "right-panned voice should be audible on right"
        );
        assert!(
            peak_l < peak_r * 0.1,
            "right-panned voice should be quiet on left"
        );
    }

    fn render_block(
        state: &mut DspState,
        params: &SynthParams,
        notes: NoteBuffer,
        n: usize,
        sample_rate: f64,
    ) -> Vec<f32> {
        let mut left = vec![1.0f32; n];
        let mut right = vec![1.0f32; n];
        let mut outputs = [&mut left[..], &mut right[..]];
        let mut buffer = AudioBuffer::from_slices_checked(&[], &mut outputs, n);
        let mut context = ProcessContext::new(sample_rate, n).with_notes(notes);
        assert!(matches!(
            SmokeSynth::process(state, params, &mut buffer, &mut context),
            ProcessStatus::Continue | ProcessStatus::TailFinished
        ));
        left
    }

    #[test]
    fn note_on_is_silent_before_sample_offset() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 48_000.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(7, 1, 69, 1.0));
        let left = render_block(&mut state, &params, notes, 32, 48_000.0);
        assert!(left[..7].iter().all(|s| *s == 0.0));
        assert!(left[7..].iter().any(|s| s.abs() > 1e-6));
        assert!(left.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn note_end_after_release() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();
        notes.push(ev_on(3, 60, 1.0));
        ingest(&mut state, &notes);
        notes.clear();
        notes.push(NoteEvent::off(0, 3, 60, 0.0));
        ingest(&mut state, &notes);
        assert!(state.table.voices()[0].is_occupied());
        assert!(!state.table.voices()[0].is_gated());
        while state.voices[0].env.is_active() {
            let _ = state.voices[0].env.next_value();
        }
        let mut out = NoteBuffer::new();
        state.table.mark_silent(0, 0);
        state.table.flush_ends(&mut out);
        assert!(matches!(out.as_slice()[0].kind, NoteEventKind::End));
        assert_eq!(out.as_slice()[0].note_id, 3);
    }

    #[test]
    fn wildcard_off_releases_all_stacked_copies() {
        let params = SynthParams::default();
        let mut state = SmokeSynth::init(&params, 44_100.0);
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(0, 1, 60, 1.0));
        notes.push(NoteEvent::on(0, 2, 60, 1.0));
        ingest(&mut state, &notes);
        assert_eq!(state.table.occupied_count(), 2);
        notes.clear();
        notes.push(NoteEvent::off(0, -1, 60, 0.0));
        ingest(&mut state, &notes);
        assert!(!state.table.voices()[0].is_gated());
        assert!(!state.table.voices()[1].is_gated());
    }
}

#[cfg(feature = "clap")]
aura::export!(SmokeSynth);

#[cfg(feature = "vst3")]
aura::export_vst3!(SmokeSynth);

#[cfg(feature = "lv2")]
aura::export_lv2!(SmokeSynth);
