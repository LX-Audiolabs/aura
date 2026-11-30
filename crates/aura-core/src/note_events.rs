//! CLAP-shaped note / expression / per-note-mod events for `process`.
//!
//! Additive to 7-bit [`crate::MidiBuffer`]. Wrappers keep filling MIDI;
//! plugins that need `note_id` or expressions read this list.

use crate::chunked_process::TimedParamEvent;

/// Wildcard used by CLAP when a field is unspecified (`-1`).
pub const NOTE_UNSPECIFIED: i32 = -1;

/// Note-scope fields shared by CLAP note / expression / per-note-mod events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteTarget {
    pub note_id: i32,
    pub port_index: i16,
    pub channel: i16,
    pub key: i16,
}

impl NoteTarget {
    pub const UNSPECIFIED: Self = Self {
        note_id: NOTE_UNSPECIFIED,
        port_index: -1,
        channel: -1,
        key: -1,
    };

    /// Host scoped this event to a voice (`note_id`, key, or channel set).
    /// Unspecified (`-1`) everywhere is mono (knob / `Params`).
    #[must_use]
    pub const fn is_voice_scoped(self) -> bool {
        self.note_id >= 0 || self.key >= 0 || self.channel >= 0
    }
}

/// CLAP note-expression id (`clap_note_expression`). Unknown values stay raw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteExpression {
    Volume,
    Pan,
    Tuning,
    Vibrato,
    Expression,
    Brightness,
    Pressure,
    /// Spec id we do not name yet — still delivered.
    Other(i32),
}

impl NoteExpression {
    #[must_use]
    pub fn from_clap(id: i32) -> Self {
        match id {
            0 => Self::Volume,
            1 => Self::Pan,
            2 => Self::Tuning,
            3 => Self::Vibrato,
            4 => Self::Expression,
            5 => Self::Brightness,
            6 => Self::Pressure,
            other => Self::Other(other),
        }
    }

    #[must_use]
    pub fn to_clap(self) -> i32 {
        match self {
            Self::Volume => 0,
            Self::Pan => 1,
            Self::Tuning => 2,
            Self::Vibrato => 3,
            Self::Expression => 4,
            Self::Brightness => 5,
            Self::Pressure => 6,
            Self::Other(id) => id,
        }
    }
}

/// What happened to a (possibly scoped) note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteEventKind {
    On {
        velocity: f64,
    },
    Off {
        velocity: f64,
    },
    Choke,
    /// Voice finished sounding (`CLAP_EVENT_NOTE_END`). Host drops poly mods.
    End,
    Expression {
        id: NoteExpression,
        value: f64,
    },
    /// Per-note `PARAM_MOD` (`note_id >= 0`). Does not touch [`crate::Params`].
    ParamMod {
        param_id: u32,
        amount: f64,
    },
    /// Per-note `PARAM_VALUE` (`note_id >= 0`). Absolute plain; not the knob.
    ParamValue {
        param_id: u32,
        plain: f64,
    },
}

/// One timed note-scoped event inside a process block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEvent {
    pub sample_offset: u32,
    /// Host note id, or [`NOTE_UNSPECIFIED`].
    pub note_id: i32,
    pub port_index: i16,
    pub channel: i16,
    pub key: i16,
    pub kind: NoteEventKind,
}

impl NoteEvent {
    #[must_use]
    pub fn on(sample_offset: u32, note_id: i32, key: i16, velocity: f64) -> Self {
        Self {
            sample_offset,
            note_id,
            port_index: 0,
            channel: 0,
            key,
            kind: NoteEventKind::On { velocity },
        }
    }

    #[must_use]
    pub fn off(sample_offset: u32, note_id: i32, key: i16, velocity: f64) -> Self {
        Self {
            sample_offset,
            note_id,
            port_index: 0,
            channel: 0,
            key,
            kind: NoteEventKind::Off { velocity },
        }
    }

    /// `CLAP_EVENT_NOTE_END` — voice silent; host can drop per-note modulators.
    #[must_use]
    pub fn end(sample_offset: u32, note_id: i32, key: i16) -> Self {
        Self {
            sample_offset,
            note_id,
            port_index: 0,
            channel: 0,
            key,
            kind: NoteEventKind::End,
        }
    }

    /// 7-bit MIDI for VST3/LV2 (On/Off/Choke only). `End` / expressions stay CLAP-native.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn to_midi1(self) -> Option<crate::MidiMessage> {
        use crate::MidiMessage;
        let key = u8::try_from(self.key.clamp(0, 127)).ok()?;
        let channel = if self.channel < 0 {
            0
        } else {
            (self.channel as u8) & 0x0F
        };
        match self.kind {
            NoteEventKind::On { velocity } => {
                let vel = (velocity * 127.0).round().clamp(0.0, 127.0) as u8;
                Some(MidiMessage::note_on(channel, key, vel.max(1)))
            }
            NoteEventKind::Off { velocity } => {
                let vel = (velocity * 127.0).round().clamp(0.0, 127.0) as u8;
                Some(MidiMessage::note_off(channel, key, vel))
            }
            NoteEventKind::Choke => Some(MidiMessage::note_off(channel, key, 0)),
            NoteEventKind::End
            | NoteEventKind::Expression { .. }
            | NoteEventKind::ParamMod { .. }
            | NoteEventKind::ParamValue { .. } => None,
        }
    }

    /// True when this event applies to the sounding voice (`-1` = wildcard).
    #[must_use]
    pub fn matches_voice(self, note_id: i32, key: i16) -> bool {
        let id_ok = self.note_id < 0 || note_id < 0 || self.note_id == note_id;
        let key_ok = self.key < 0 || key < 0 || self.key == key;
        id_ok && key_ok
    }
}

/// Ordered note events for one audio block (same insert rules as MIDI).
#[derive(Debug, Default)]
pub struct NoteBuffer {
    events: Vec<NoteEvent>,
    limit: Option<usize>,
    overflowed: bool,
}

impl Clone for NoteBuffer {
    fn clone(&self) -> Self {
        let mut events = Vec::with_capacity(self.limit.unwrap_or(self.events.len()));
        events.extend_from_slice(&self.events);
        Self {
            events,
            limit: self.limit,
            overflowed: self.overflowed,
        }
    }
}

fn event_sort_key(ev: &NoteEvent) -> (u32, u8) {
    let rank = match ev.kind {
        NoteEventKind::Off { .. } | NoteEventKind::Choke | NoteEventKind::End => 0,
        NoteEventKind::On { .. } => 1,
        NoteEventKind::Expression { .. }
        | NoteEventKind::ParamMod { .. }
        | NoteEventKind::ParamValue { .. } => 2,
    };
    (ev.sample_offset, rank)
}

impl NoteBuffer {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            events: Vec::new(),
            limit: None,
            overflowed: false,
        }
    }

    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            events: Vec::with_capacity(cap),
            limit: None,
            overflowed: false,
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.overflowed = false;
    }

    /// Prepare a maximum event count. May allocate; call outside the audio callback.
    /// Existing events beyond the limit are discarded and reported as overflow.
    pub fn set_limit(&mut self, limit: usize) {
        if self.events.len() > limit {
            self.events.truncate(limit);
            self.overflowed = true;
        }
        self.events.reserve(limit.saturating_sub(self.events.len()));
        self.limit = Some(limit);
    }

    /// Whether an event was dropped since the last [`Self::clear`].
    #[must_use]
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    pub fn reserve(&mut self, additional: usize) {
        self.events.reserve(additional);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn push(&mut self, ev: NoteEvent) {
        self.try_push(ev);
    }

    /// Insert an event, returning false on overflow in bounded mode.
    /// After [`Self::set_limit`], insertion never allocates.
    pub fn try_push(&mut self, ev: NoteEvent) -> bool {
        if self.limit.is_some_and(|limit| self.events.len() >= limit) {
            self.overflowed = true;
            return false;
        }
        let key = event_sort_key(&ev);
        if self
            .events
            .last()
            .is_none_or(|last| event_sort_key(last) <= key)
        {
            self.events.push(ev);
        } else {
            let index = self
                .events
                .partition_point(|event| event_sort_key(event) <= key);
            self.events.insert(index, ev);
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = NoteEvent> + '_ {
        self.events.iter().copied()
    }

    pub fn iter_range(&self, start: u32, end: u32) -> impl Iterator<Item = NoteEvent> + '_ {
        let first = self
            .events
            .partition_point(|event| event.sample_offset < start);
        let last = self
            .events
            .partition_point(|event| event.sample_offset < end.max(start));
        self.events[first..last].iter().copied()
    }

    #[must_use]
    pub fn slice_rebased(&self, start: u32, end: u32) -> Self {
        let mut out = Self::with_capacity(self.events.len());
        out.copy_range_rebased(self, start, end);
        out
    }

    /// Like [`slice_rebased`](Self::slice_rebased) into an existing buffer (no new `Vec`).
    pub fn copy_range_rebased(&mut self, src: &Self, start: u32, end: u32) {
        self.clear();
        for mut ev in src.iter_range(start, end) {
            ev.sample_offset = ev.sample_offset.saturating_sub(start);
            self.push(ev);
        }
    }

    #[must_use]
    pub fn as_slice(&self) -> &[NoteEvent] {
        &self.events
    }
}

/// Append On/Off/Choke from `notes` as 7-bit MIDI (VST3/LV2 out).
pub fn append_notes_as_midi(midi: &mut crate::MidiBuffer, notes: &NoteBuffer) {
    for ev in notes.iter() {
        if let Some(msg) = ev.to_midi1() {
            midi.push(ev.sample_offset, msg);
        }
    }
}

/// Append Note-On/Off and All-Sound/Notes-Off (CC 120/123) from `midi` as CLAP notes.
///
/// Does not clear `notes`. Other MIDI messages are skipped. Note-On with
/// velocity 0 follows [`crate::MidiMessage::is_note_off`].
pub fn append_midi_as_notes(notes: &mut NoteBuffer, midi: &crate::MidiBuffer) {
    for ev in midi.iter() {
        let msg = ev.message;
        if matches!(msg.status, crate::MidiStatus::ControlChange) && matches!(msg.data1, 120 | 123)
        {
            notes.push(NoteEvent {
                sample_offset: ev.sample_offset,
                note_id: NOTE_UNSPECIFIED,
                port_index: -1,
                channel: -1,
                key: -1,
                kind: NoteEventKind::Choke,
            });
            continue;
        }
        let Some(note) = msg.note_number() else {
            continue;
        };
        let key = i16::from(note);
        let note_id = i32::from(note);
        let channel = i16::from(msg.channel);
        if msg.is_note_on() {
            notes.push(NoteEvent {
                sample_offset: ev.sample_offset,
                note_id,
                port_index: 0,
                channel,
                key,
                kind: NoteEventKind::On {
                    velocity: f64::from(msg.data2) / 127.0,
                },
            });
        } else if msg.is_note_off() {
            notes.push(NoteEvent {
                sample_offset: ev.sample_offset,
                note_id,
                port_index: 0,
                channel,
                key,
                kind: NoteEventKind::Off { velocity: 0.0 },
            });
        }
    }
}

/// Append MIDI channel-voice note events from UMP, retaining MIDI 2 velocity.
///
/// `note_id` follows the MIDI 1 fallback policy (key as id); MIDI 2 UMP has no
/// host note id. Group maps to `port_index`, channel stays explicit.
pub fn append_ump_as_notes(notes: &mut NoteBuffer, ump: &crate::UmpBuffer) {
    append_ump_as_notes_inner(notes, ump, None, usize::MAX);
}

/// Append at most `limit` note events from UMP. Format shells use this to keep
/// conversion within their preallocated process-event budget.
pub fn append_ump_as_notes_limited(notes: &mut NoteBuffer, ump: &crate::UmpBuffer, limit: usize) {
    append_ump_as_notes_inner(notes, ump, None, limit);
}

/// Append channel-voice note events from only the selected UMP message type.
/// MIDI 1.0 CV uses type `0x2`; MIDI 2.0 CV uses type `0x4`.
pub fn append_ump_as_notes_for_type(
    notes: &mut NoteBuffer,
    ump: &crate::UmpBuffer,
    message_type: u8,
    limit: usize,
) {
    append_ump_as_notes_inner(notes, ump, Some(message_type), limit);
}

fn append_ump_as_notes_inner(
    notes: &mut NoteBuffer,
    ump: &crate::UmpBuffer,
    message_type: Option<u8>,
    limit: usize,
) {
    let start_len = notes.len();
    for ev in ump.iter() {
        if notes.len() - start_len >= limit {
            break;
        }
        let packet = ev.packet;
        if message_type.is_some_and(|message_type| packet.message_type() != message_type) {
            continue;
        }
        let Some(key) = packet.note() else {
            continue;
        };
        let Some(velocity) = packet.velocity_u16() else {
            continue;
        };
        let Some(channel) = packet.channel() else {
            continue;
        };
        let kind = if packet.is_note_on() {
            NoteEventKind::On {
                velocity: f64::from(velocity) / f64::from(u16::MAX),
            }
        } else if packet.is_note_off() {
            NoteEventKind::Off {
                velocity: f64::from(velocity) / f64::from(u16::MAX),
            }
        } else {
            continue;
        };
        let key = i16::from(key);
        notes.push(NoteEvent {
            sample_offset: ev.sample_offset,
            note_id: i32::from(key),
            port_index: i16::from(packet.group()),
            channel: i16::from(channel),
            key,
            kind,
        });
    }
}

/// Prefer CLAP notes when the host sent any; otherwise fill `scratch` from MIDI.
///
/// When `notes` is non-empty, `scratch` is left untouched.
pub fn notes_or_midi<'a>(
    notes: &'a NoteBuffer,
    midi: &crate::MidiBuffer,
    scratch: &'a mut NoteBuffer,
) -> &'a NoteBuffer {
    if !notes.is_empty() {
        return notes;
    }
    scratch.clear();
    append_midi_as_notes(scratch, midi);
    scratch
}

/// Sorted unique split points in `0..=frames` (always includes `0` and `frames`).
///
/// Interior points are note `sample_offset`s with `0 < t < frames`. An event at
/// `frames` belongs to the next block and is not a split.
pub fn note_split_points_into(out: &mut Vec<u32>, frames: u32, notes: &NoteBuffer) {
    out.clear();
    out.push(0);
    out.push(frames);
    for ev in notes.iter() {
        let t = ev.sample_offset;
        if t > 0 && t < frames {
            out.push(t);
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// Allocating wrapper around [`note_split_points_into`].
#[must_use]
pub fn note_split_points(frames: u32, notes: &NoteBuffer) -> Vec<u32> {
    let mut out = Vec::new();
    note_split_points_into(&mut out, frames, notes);
    out
}

/// Mono `PARAM_MOD` (`note_id < 0`) → timed params. Per-note → [`NoteBuffer`].
pub fn route_param_mod(
    timed: &mut Vec<TimedParamEvent>,
    notes: &mut NoteBuffer,
    sample_offset: u32,
    param_id: u32,
    amount: f64,
    target: NoteTarget,
) {
    if target.is_voice_scoped() {
        notes.push(NoteEvent {
            sample_offset,
            note_id: target.note_id,
            port_index: target.port_index,
            channel: target.channel,
            key: target.key,
            kind: NoteEventKind::ParamMod { param_id, amount },
        });
    } else {
        timed.push(TimedParamEvent::Mod {
            sample_offset,
            id: param_id,
            amount,
        });
    }
}

/// Mono `PARAM_VALUE` (`note_id < 0`) → timed params. Per-note → [`NoteBuffer`].
pub fn route_param_value(
    timed: &mut Vec<TimedParamEvent>,
    notes: &mut NoteBuffer,
    sample_offset: u32,
    param_id: u32,
    plain: f64,
    target: NoteTarget,
) {
    if target.is_voice_scoped() {
        notes.push(NoteEvent {
            sample_offset,
            note_id: target.note_id,
            port_index: target.port_index,
            channel: target.channel,
            key: target.key,
            kind: NoteEventKind::ParamValue { param_id, plain },
        });
    } else {
        timed.push(TimedParamEvent::Value {
            sample_offset,
            id: param_id,
            plain,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_ranges_preserve_fifo_and_half_open_boundaries() {
        let mut notes = NoteBuffer::new();
        for (offset, id) in [(0, 1), (5, 2), (5, 3), (10, 4), (u32::MAX, 5)] {
            notes.push(NoteEvent::on(offset, id, 60, 1.0));
        }
        for (start, end, expected) in [
            (0, 5, vec![1]),
            (5, 10, vec![2, 3]),
            (6, 11, vec![4]),
            (5, 5, vec![]),
            (10, 5, vec![]),
            (u32::MAX, 0, vec![]),
            (u32::MAX, u32::MAX, vec![]),
            (11, u32::MAX, vec![]),
        ] {
            assert_eq!(
                notes
                    .iter_range(start, end)
                    .map(|event| event.note_id)
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(NoteBuffer::new().iter_range(5, 0).count(), 0);
        assert_eq!(NoteBuffer::new().iter_range(0, 5).count(), 0);
    }

    #[test]
    fn bounded_note_clone_retains_storage_and_zero_limit_rejects() {
        let mut notes = NoteBuffer::new();
        notes.set_limit(4);
        let mut notes = notes.clone();
        let capacity = notes.events.capacity();
        for offset in 0..4 {
            notes.push(NoteEvent::on(offset, 1, 60, 1.0));
        }
        assert_eq!(notes.len(), 4);
        assert_eq!(notes.events.capacity(), capacity);
        notes.set_limit(0);
        assert!(notes.is_empty());
        assert!(notes.overflowed());
        notes.clear();
        assert!(!notes.try_push(NoteEvent::on(0, 1, 60, 1.0)));
    }

    #[test]
    fn bounded_notes_preserve_capacity_fifo_and_report_overflow() {
        let mut notes = NoteBuffer::new();
        notes.set_limit(4);
        let capacity = notes.events.capacity();
        for (offset, id) in [(8, 1), (8, 2), (0, 3), (8, 4)] {
            assert!(notes.try_push(NoteEvent::on(offset, id, 60, 1.0)));
        }
        assert!(!notes.overflowed());
        assert!(!notes.try_push(NoteEvent::off(9, 1, 60, 0.0)));
        assert!(notes.overflowed());
        assert_eq!(notes.events.capacity(), capacity);
        assert_eq!(
            notes.iter().map(|e| e.note_id).collect::<Vec<_>>(),
            vec![3, 1, 2, 4]
        );
        notes.clear();
        assert!(!notes.overflowed());
        assert!(notes.try_push(NoteEvent::off(0, 1, 60, 0.0)));
    }

    #[test]
    fn equal_offset_off_inserts_before_on() {
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(8, 1, 60, 1.0));
        notes.push(NoteEvent::off(8, 1, 60, 0.0));
        notes.push(NoteEvent::on(8, 2, 61, 1.0));
        let kinds: Vec<_> = notes.iter().map(|event| event.kind).collect();
        assert!(matches!(
            kinds.as_slice(),
            [
                NoteEventKind::Off { .. },
                NoteEventKind::On { .. },
                NoteEventKind::On { .. }
            ]
        ));
        assert_eq!(
            notes.iter().map(|event| event.note_id).collect::<Vec<_>>(),
            vec![1, 1, 2]
        );
    }

    #[test]
    fn bounded_note_copy_does_not_grow() {
        let mut source = NoteBuffer::new();
        source.push(NoteEvent::on(2, 1, 60, 1.0));
        source.push(NoteEvent::off(4, 1, 60, 0.0));
        let mut dest = NoteBuffer::new();
        dest.set_limit(1);
        let capacity = dest.events.capacity();
        dest.copy_range_rebased(&source, 2, 5);
        assert_eq!(dest.len(), 1);
        assert_eq!(dest.as_slice()[0].sample_offset, 0);
        assert!(dest.overflowed());
        assert_eq!(dest.events.capacity(), capacity);
    }

    #[test]
    fn poly_mod_does_not_enter_timed_params() {
        let mut timed = Vec::new();
        let mut notes = NoteBuffer::new();
        route_param_mod(
            &mut timed,
            &mut notes,
            8,
            1,
            0.25,
            NoteTarget {
                note_id: 7,
                port_index: 0,
                channel: 0,
                key: 60,
            },
        );
        route_param_mod(&mut timed, &mut notes, 0, 1, 0.1, NoteTarget::UNSPECIFIED);
        route_param_mod(
            &mut timed,
            &mut notes,
            4,
            1,
            0.5,
            NoteTarget {
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: 60,
            },
        );
        assert_eq!(timed.len(), 1);
        assert_eq!(notes.len(), 2);
        assert!(matches!(
            timed[0],
            TimedParamEvent::Mod {
                sample_offset: 0,
                id: 1,
                amount: a
            } if (a - 0.1).abs() < 1e-12
        ));
        let by_id = notes.iter().find(|e| e.note_id == 7).expect("note_id");
        assert_eq!(by_id.sample_offset, 8);
        assert!(matches!(
            by_id.kind,
            NoteEventKind::ParamMod {
                param_id: 1,
                amount: a
            } if (a - 0.25).abs() < 1e-12
        ));
        let by_key = notes
            .iter()
            .find(|e| e.note_id < 0 && e.key == 60)
            .expect("key");
        assert!(matches!(
            by_key.kind,
            NoteEventKind::ParamMod {
                amount: a,
                ..
            } if (a - 0.5).abs() < 1e-12
        ));
    }

    #[test]
    fn slice_rebases_and_matches_voice() {
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(10, 1, 60, 0.8));
        notes.push(NoteEvent {
            sample_offset: 20,
            note_id: 1,
            port_index: 0,
            channel: 0,
            key: 60,
            kind: NoteEventKind::Expression {
                id: NoteExpression::Tuning,
                value: 0.5,
            },
        });
        notes.push(NoteEvent::on(40, 2, 64, 0.5));
        let chunk = notes.slice_rebased(10, 30);
        assert_eq!(chunk.len(), 2);
        assert_eq!(chunk.as_slice()[0].sample_offset, 0);
        assert_eq!(chunk.as_slice()[1].sample_offset, 10);
        assert!(chunk.as_slice()[1].matches_voice(1, 60));
        assert!(!chunk.as_slice()[1].matches_voice(2, 64));
    }

    #[test]
    fn copy_range_rebased_reuses_buffer() {
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(10, 1, 60, 0.8));
        notes.push(NoteEvent::on(40, 2, 64, 0.5));
        let mut dest = NoteBuffer::with_capacity(8);
        dest.copy_range_rebased(&notes, 10, 30);
        assert_eq!(dest.len(), 1);
        assert_eq!(dest.as_slice()[0].sample_offset, 0);
        dest.copy_range_rebased(&notes, 0, 50);
        assert_eq!(dest.len(), 2);
    }

    #[test]
    fn end_and_to_midi1() {
        let end = NoteEvent::end(8, 3, 60);
        assert!(matches!(end.kind, NoteEventKind::End));
        assert!(end.to_midi1().is_none());
        let on = NoteEvent::on(0, 1, 64, 0.5);
        let msg = on.to_midi1().expect("on");
        assert!(msg.is_note_on());
        assert_eq!(msg.note_number(), Some(64));
        let off = NoteEvent::off(4, 1, 64, 0.0);
        assert!(
            off.to_midi1()
                .is_some_and(aura_midi::MidiMessage::is_note_off)
        );
        let mut midi = crate::MidiBuffer::new();
        let mut notes = NoteBuffer::new();
        notes.push(on);
        notes.push(end);
        append_notes_as_midi(&mut midi, &notes);
        assert_eq!(midi.len(), 1);
    }

    #[test]
    fn append_midi_as_notes_maps_on_off_and_all_notes_off() {
        let mut midi = crate::MidiBuffer::new();
        midi.push(3, crate::MidiMessage::note_on(0, 69, 100));
        midi.push(9, crate::MidiMessage::note_off(0, 69, 0));
        midi.push(11, crate::MidiMessage::raw(0xB0, 123, 0));
        midi.push(12, crate::MidiMessage::raw(0xB0, 1, 64));
        let mut notes = NoteBuffer::new();
        append_midi_as_notes(&mut notes, &midi);
        assert_eq!(notes.len(), 3);
        assert_eq!(
            notes.iter().next().unwrap(),
            NoteEvent::on(3, 69, 69, 100.0 / 127.0)
        );
        let off = notes.iter().nth(1).unwrap();
        assert!(matches!(off.kind, NoteEventKind::Off { .. }));
        assert_eq!(off.sample_offset, 9);
        let choke = notes.iter().nth(2).unwrap();
        assert_eq!(choke.kind, NoteEventKind::Choke);
        assert_eq!(choke.note_id, NOTE_UNSPECIFIED);
        assert_eq!(choke.key, -1);
    }

    #[test]
    fn midi2_ump_notes_keep_16_bit_velocity_and_group() {
        let mut ump = crate::UmpBuffer::new();
        ump.push(12, crate::Ump::midi2_note_on(3, 2, 64, 0x8000));
        let mut notes = NoteBuffer::new();
        append_ump_as_notes(&mut notes, &ump);
        let note = notes.iter().next().unwrap();
        assert_eq!(note.sample_offset, 12);
        assert_eq!((note.port_index, note.channel, note.key), (3, 2, 64));
        assert!(
            matches!(note.kind, NoteEventKind::On { velocity } if (velocity - f64::from(0x8000u16) / 65535.0).abs() < 1e-12)
        );
    }

    #[test]
    fn notes_or_midi_prefers_clap_notes() {
        let mut clap = NoteBuffer::new();
        clap.push(NoteEvent::on(0, 1, 60, 1.0));
        let mut midi = crate::MidiBuffer::new();
        midi.push(0, crate::MidiMessage::note_on(0, 69, 100));
        let mut scratch = NoteBuffer::new();
        let got = notes_or_midi(&clap, &midi, &mut scratch);
        assert_eq!(got.len(), 1);
        assert_eq!(got.iter().next().unwrap().key, 60);
        assert!(scratch.is_empty());
    }

    #[test]
    fn notes_or_midi_falls_back_to_midi() {
        let clap = NoteBuffer::new();
        let mut midi = crate::MidiBuffer::new();
        midi.push(4, crate::MidiMessage::note_on(2, 64, 90));
        let mut scratch = NoteBuffer::new();
        scratch.push(NoteEvent::on(99, 1, 1, 1.0));
        let got = notes_or_midi(&clap, &midi, &mut scratch);
        assert_eq!(got.len(), 1);
        let ev = got.iter().next().unwrap();
        assert_eq!(ev.key, 64);
        assert_eq!(ev.sample_offset, 4);
        assert_eq!(ev.channel, 2);
    }

    #[test]
    fn note_split_points_empty_is_block_bounds() {
        let notes = NoteBuffer::new();
        assert_eq!(note_split_points(32, &notes), vec![0, 32]);
    }

    #[test]
    fn note_split_points_inserts_interior_offsets() {
        let mut notes = NoteBuffer::new();
        notes.push(NoteEvent::on(7, 1, 69, 1.0));
        notes.push(NoteEvent::off(7, 1, 69, 0.0));
        notes.push(NoteEvent::off(32, 1, 69, 0.0));
        notes.push(NoteEvent::on(40, 2, 60, 1.0));
        notes.push(NoteEvent::on(0, 3, 61, 1.0));
        assert_eq!(note_split_points(32, &notes), vec![0, 7, 32]);
    }
}
