//! Time-stamped MIDI / UMP event lists for one process block (JUCE `MidiBuffer`).

use crate::message::MidiMessage;
use crate::ump::Ump;

/// One MIDI message at a sample offset within the current block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    /// Sample offset into the process block (`0..num_samples`).
    pub sample_offset: u32,
    pub message: MidiMessage,
}

/// Ordered MIDI events for one audio block. Sorted by [`MidiEvent::sample_offset`].
///
/// Format wrappers fill this from host event lists; synth/FX read it in
/// `process`. Call [`MidiBuffer::set_limit`] before processing to prevent growth
/// on the audio thread; [`MidiBuffer::clear`] reuses the prepared storage.
#[derive(Debug, Default)]
pub struct MidiBuffer {
    events: Vec<MidiEvent>,
    limit: Option<usize>,
    overflowed: bool,
}

impl Clone for MidiBuffer {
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

impl MidiBuffer {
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

    /// Push an event. Keeps order by sample offset (stable insert).
    pub fn push(&mut self, sample_offset: u32, message: MidiMessage) {
        self.try_push(sample_offset, message);
    }

    /// Insert an event, returning false on overflow in bounded mode.
    /// After [`Self::set_limit`], insertion never allocates.
    pub fn try_push(&mut self, sample_offset: u32, message: MidiMessage) -> bool {
        if self.limit.is_some_and(|limit| self.events.len() >= limit) {
            self.overflowed = true;
            return false;
        }
        let ev = MidiEvent {
            sample_offset,
            message,
        };
        if self
            .events
            .last()
            .is_none_or(|last| last.sample_offset <= sample_offset)
        {
            self.events.push(ev);
        } else {
            let index = self
                .events
                .partition_point(|event| event.sample_offset <= sample_offset);
            self.events.insert(index, ev);
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = MidiEvent> + '_ {
        self.events.iter().copied()
    }

    /// Events with `sample_offset` in `start..end` (half-open).
    pub fn iter_range(&self, start: u32, end: u32) -> impl Iterator<Item = MidiEvent> + '_ {
        let first = self
            .events
            .partition_point(|event| event.sample_offset < start);
        let last = self
            .events
            .partition_point(|event| event.sample_offset < end.max(start));
        self.events[first..last].iter().copied()
    }

    /// Copy events in `start..end` with offsets rebased to `0` (chunk process).
    #[must_use]
    pub fn slice_rebased(&self, start: u32, end: u32) -> Self {
        let mut out = Self::with_capacity(self.events.len());
        out.copy_range_rebased(self, start, end);
        out
    }

    /// Like [`slice_rebased`](Self::slice_rebased) into an existing buffer (no new `Vec`).
    pub fn copy_range_rebased(&mut self, src: &Self, start: u32, end: u32) {
        self.clear();
        for ev in src.iter_range(start, end) {
            self.push(ev.sample_offset.saturating_sub(start), ev.message);
        }
    }

    /// Append events, adding `base` to each sample offset (merge chunk outs).
    pub fn extend_rebased(&mut self, other: &Self, base: u32) {
        for ev in other.iter() {
            self.push(ev.sample_offset.saturating_add(base), ev.message);
        }
    }

    #[must_use]
    pub fn as_slice(&self) -> &[MidiEvent] {
        &self.events
    }
}

/// One Universal MIDI Packet at a sample offset within the current block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UmpEvent {
    pub sample_offset: u32,
    pub packet: Ump,
}

/// Ordered UMP events for one audio block. Same insert / rebase rules as [`MidiBuffer`].
///
/// CLAP fills this from `CLAP_EVENT_MIDI2` (native) and `CLAP_EVENT_MIDI`
/// (wrapped as type-0x2 UMP). VST3/LV2 lift 7-bit MIDI the same way.
/// Packets that have no MIDI 1 image (per-note pitch bend, `SysEx8`, Flex)
/// stay here only.
#[derive(Debug, Default)]
pub struct UmpBuffer {
    events: Vec<UmpEvent>,
    limit: Option<usize>,
    overflowed: bool,
}

impl Clone for UmpBuffer {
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

impl UmpBuffer {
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

    pub fn push(&mut self, sample_offset: u32, packet: Ump) {
        self.try_push(sample_offset, packet);
    }

    /// Insert an event, returning false on overflow in bounded mode.
    /// After [`Self::set_limit`], insertion never allocates.
    pub fn try_push(&mut self, sample_offset: u32, packet: Ump) -> bool {
        if self.limit.is_some_and(|limit| self.events.len() >= limit) {
            self.overflowed = true;
            return false;
        }
        let ev = UmpEvent {
            sample_offset,
            packet,
        };
        if self
            .events
            .last()
            .is_none_or(|last| last.sample_offset <= sample_offset)
        {
            self.events.push(ev);
        } else {
            let index = self
                .events
                .partition_point(|event| event.sample_offset <= sample_offset);
            self.events.insert(index, ev);
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = UmpEvent> + '_ {
        self.events.iter().copied()
    }

    /// MIDI 2 per-note pitch-bend packets, retaining block offsets and scope.
    pub fn iter_per_note_pitch_bend(&self) -> impl Iterator<Item = UmpEvent> + '_ {
        self.events
            .iter()
            .copied()
            .filter(|event| event.packet.is_per_note_pitch_bend())
    }

    pub fn iter_range(&self, start: u32, end: u32) -> impl Iterator<Item = UmpEvent> + '_ {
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

    pub fn copy_range_rebased(&mut self, src: &Self, start: u32, end: u32) {
        self.clear();
        for ev in src.iter_range(start, end) {
            self.push(ev.sample_offset.saturating_sub(start), ev.packet);
        }
    }

    #[must_use]
    pub fn as_slice(&self) -> &[UmpEvent] {
        &self.events
    }
}

/// Lift 7-bit MIDI into type-0x2 UMP (VST3/LV2 → process `ump`).
pub fn append_midi_as_ump(ump: &mut UmpBuffer, midi: &MidiBuffer) {
    for ev in midi.iter() {
        ump.push(ev.sample_offset, Ump::from_midi1(ev.message));
    }
}

/// Down-convert UMP that has a MIDI 1 image (VST3/LV2 out). Per-note PB / `SysEx8` / Flex stay behind.
pub fn append_ump_as_midi(midi: &mut MidiBuffer, ump: &UmpBuffer) {
    for ev in ump.iter() {
        if let Some(msg) = ev.packet.to_midi1() {
            midi.push(ev.sample_offset, msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::MidiMessage;

    #[test]
    fn bounded_clones_retain_prepared_storage_and_zero_limits_reject() {
        let mut midi = MidiBuffer::new();
        midi.set_limit(4);
        let mut midi = midi.clone();
        let midi_capacity = midi.events.capacity();
        let mut ump = UmpBuffer::new();
        ump.set_limit(4);
        let mut ump = ump.clone();
        let ump_capacity = ump.events.capacity();
        for offset in 0..4 {
            midi.push(offset, MidiMessage::note_on(0, 60, 100));
            ump.push(offset, Ump::midi2_note_on(0, 0, 60, 100));
        }
        assert_eq!(midi.len(), 4);
        assert_eq!(ump.len(), 4);
        assert_eq!(midi.events.capacity(), midi_capacity);
        assert_eq!(ump.events.capacity(), ump_capacity);
        midi.set_limit(0);
        ump.set_limit(0);
        assert!(midi.is_empty() && ump.is_empty());
        assert!(midi.overflowed() && ump.overflowed());
        midi.clear();
        ump.clear();
        assert!(!midi.try_push(0, MidiMessage::note_on(0, 60, 100)));
        assert!(!ump.try_push(0, Ump::midi2_note_on(0, 0, 60, 100)));
    }

    #[test]
    fn bounded_midi_preserves_capacity_order_and_reports_overflow() {
        let mut buf = MidiBuffer::new();
        buf.set_limit(4);
        let capacity = buf.events.capacity();
        for (offset, key) in [(10, 60), (10, 61), (0, 62), (10, 63)] {
            assert!(buf.try_push(offset, MidiMessage::note_on(0, key, 100)));
        }
        assert!(!buf.overflowed());
        assert!(!buf.try_push(1, MidiMessage::note_off(0, 60, 0)));
        assert!(buf.overflowed());
        assert_eq!(buf.events.capacity(), capacity);
        assert_eq!(
            buf.iter()
                .map(|e| e.message.note_number().unwrap())
                .collect::<Vec<_>>(),
            vec![62, 60, 61, 63]
        );
        buf.clear();
        assert!(!buf.overflowed());
        assert!(buf.try_push(0, MidiMessage::note_off(0, 60, 0)));
    }

    #[test]
    fn bounded_copy_and_extend_do_not_grow_midi() {
        let mut source = MidiBuffer::new();
        source.push(2, MidiMessage::note_on(0, 60, 100));
        source.push(4, MidiMessage::note_off(0, 60, 0));
        let mut dest = MidiBuffer::new();
        dest.set_limit(1);
        let capacity = dest.events.capacity();
        dest.copy_range_rebased(&source, 2, 5);
        assert_eq!(dest.len(), 1);
        assert_eq!(dest.as_slice()[0].sample_offset, 0);
        assert!(dest.overflowed());
        dest.clear();
        dest.extend_rebased(&source, 3);
        assert_eq!(dest.len(), 1);
        assert!(dest.overflowed());
        assert_eq!(dest.events.capacity(), capacity);
    }

    #[test]
    fn bounded_ump_push_and_copy_preserve_capacity_and_fifo() {
        let mut source = UmpBuffer::new();
        for (offset, key) in [(8, 60), (8, 61), (0, 62), (8, 63)] {
            source.push(offset, Ump::midi2_note_on(0, 0, key, 100));
        }
        assert_eq!(
            source
                .iter()
                .map(|e| e.packet.note().unwrap())
                .collect::<Vec<_>>(),
            vec![62, 60, 61, 63]
        );
        let mut dest = UmpBuffer::new();
        dest.set_limit(2);
        let capacity = dest.events.capacity();
        dest.copy_range_rebased(&source, 0, 9);
        assert_eq!(dest.len(), 2);
        assert!(dest.overflowed());
        assert!(!dest.try_push(9, Ump::midi2_note_on(0, 0, 64, 100)));
        assert_eq!(dest.events.capacity(), capacity);
        dest.clear();
        assert!(!dest.overflowed());
        assert!(dest.try_push(8, Ump::midi2_note_on(0, 0, 60, 100)));
        assert!(dest.try_push(0, Ump::midi2_note_on(0, 0, 61, 100)));
        assert!(!dest.overflowed());
    }

    #[test]
    fn push_sorts_by_offset() {
        let mut buf = MidiBuffer::new();
        buf.push(10, MidiMessage::note_on(0, 60, 100));
        buf.push(0, MidiMessage::note_on(0, 48, 80));
        buf.push(10, MidiMessage::note_off(0, 60, 0));
        let offs: Vec<_> = buf.iter().map(|e| e.sample_offset).collect();
        assert_eq!(offs, vec![0, 10, 10]);
        assert!(buf.as_slice()[1].message.is_note_on());
        assert!(buf.as_slice()[2].message.is_note_off());
    }

    #[test]
    fn midi_and_ump_ranges_preserve_fifo_and_half_open_boundaries() {
        let mut midi = MidiBuffer::new();
        let mut ump = UmpBuffer::new();
        for (offset, key) in [(0, 60), (5, 61), (5, 62), (10, 63), (u32::MAX, 64)] {
            midi.push(offset, MidiMessage::note_on(0, key, 100));
            ump.push(offset, Ump::midi2_note_on(0, 0, key, 100));
        }
        for (start, end, expected) in [
            (0, 5, vec![60]),
            (5, 10, vec![61, 62]),
            (6, 11, vec![63]),
            (5, 5, vec![]),
            (10, 5, vec![]),
            (u32::MAX, 0, vec![]),
            (u32::MAX, u32::MAX, vec![]),
            (11, u32::MAX, vec![]),
        ] {
            assert_eq!(
                midi.iter_range(start, end)
                    .map(|event| event.message.note_number().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(
                ump.iter_range(start, end)
                    .map(|event| event.packet.note().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(MidiBuffer::new().iter_range(5, 0).count(), 0);
        assert_eq!(UmpBuffer::new().iter_range(0, 5).count(), 0);
    }

    #[test]
    fn iter_range() {
        let mut buf = MidiBuffer::new();
        buf.push(0, MidiMessage::note_on(0, 60, 100));
        buf.push(5, MidiMessage::control_change(0, 1, 64));
        buf.push(10, MidiMessage::note_off(0, 60, 0));
        assert_eq!(buf.iter_range(0, 5).count(), 1);
        assert_eq!(buf.iter_range(5, 11).count(), 2);
    }

    #[test]
    fn copy_range_rebased_preserves_order() {
        let mut buf = MidiBuffer::new();
        buf.push(4, MidiMessage::note_on(0, 60, 100));
        buf.push(12, MidiMessage::note_off(0, 60, 0));
        let mut dest = MidiBuffer::with_capacity(4);
        dest.copy_range_rebased(&buf, 4, 13);
        assert_eq!(dest.len(), 2);
        assert_eq!(dest.as_slice()[0].sample_offset, 0);
        assert_eq!(dest.as_slice()[1].sample_offset, 8);
    }

    #[test]
    fn ump_buffer_keeps_per_note_pb() {
        let mut ump = UmpBuffer::new();
        let pb = Ump::midi2_per_note_pitch_bend(0, 0, 60, 0x8000_0000);
        ump.push(4, pb);
        ump.push(0, Ump::from_midi1(MidiMessage::note_on(0, 60, 100)));
        assert_eq!(ump.len(), 2);
        assert_eq!(ump.as_slice()[0].sample_offset, 0);
        assert!(ump.as_slice()[1].packet.is_per_note_pitch_bend());
        let mut midi = MidiBuffer::new();
        append_ump_as_midi(&mut midi, &ump);
        assert_eq!(midi.len(), 1);
        assert!(midi.as_slice()[0].message.is_note_on());
    }

    #[test]
    fn iter_per_note_pitch_bend_filters_channel_voice_packets() {
        let mut ump = UmpBuffer::new();
        ump.push(0, Ump::midi2_note_on(0, 0, 60, 0x8000));
        ump.push(4, Ump::midi2_per_note_pitch_bend(0, 2, 64, 0xC000_0000));
        let events: Vec<_> = ump.iter_per_note_pitch_bend().collect();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].sample_offset, 4);
        assert_eq!(events[0].packet.note(), Some(64));
    }
}
