//! Sample-accurate automation chunking.
//!
//! Host events carry a sample offset (`time`) within the block. For parameters
//! with [`ParamFlags::CHUNKED`](aura_params::ParamFlags::CHUNKED), the format
//! wrapper splits the audio block at those offsets so each `process` call sees
//! a constant set of param targets for its sub-range.
//!
//! Non-`CHUNKED` params apply at block start (last event wins) — no split.
//! [`TimedParamEvent::Mod`] never splits: last mono amount applies at block start.

use std::collections::HashSet;

use aura_params::{ParamFlags, ParamInfo, Params};

/// O(1) id → CHUNKED lookup. Built on the main thread from [`ParamInfo`].
#[derive(Clone, Debug, Default)]
pub struct ChunkedIds {
    ids: HashSet<u32>,
}

impl ChunkedIds {
    #[must_use]
    pub fn from_infos(infos: &[ParamInfo]) -> Self {
        Self {
            ids: infos
                .iter()
                .filter(|i| i.flags.contains(ParamFlags::CHUNKED))
                .map(|i| i.id)
                .collect(),
        }
    }

    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }
}

/// Timed host → plugin parameter event (value or mono modulation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimedParamEvent {
    /// Absolute base value (CLAP `PARAM_VALUE` / host automation).
    Value {
        sample_offset: u32,
        id: u32,
        plain: f64,
    },
    /// Non-destructive modulation offset (CLAP `PARAM_MOD`).
    ///
    /// Effective DSP target = clamp(base + amount). Host UI still shows base.
    Mod {
        sample_offset: u32,
        id: u32,
        amount: f64,
    },
}

impl TimedParamEvent {
    #[must_use]
    pub fn sample_offset(self) -> u32 {
        match self {
            Self::Value { sample_offset, .. } | Self::Mod { sample_offset, .. } => sample_offset,
        }
    }

    #[must_use]
    pub fn param_id(self) -> u32 {
        match self {
            Self::Value { id, .. } | Self::Mod { id, .. } => id,
        }
    }
}

/// Whether this event should force a sub-block split.
///
/// Only [`TimedParamEvent::Value`] on a `CHUNKED` id splits. [`TimedParamEvent::Mod`]
/// never splits (last amount at block start). Unknown ids do not split.
#[must_use]
pub fn is_split_event(event: &TimedParamEvent, chunked: &ChunkedIds) -> bool {
    match *event {
        TimedParamEvent::Mod { .. } => false,
        TimedParamEvent::Value { id, .. } => chunked.contains(id),
    }
}

/// Write sorted unique split points into `out` (always includes `0` and `frames`).
///
/// Split candidates: sample offsets of [`is_split_event`] events with
/// `0 < t < frames`.
pub fn split_points_into(
    out: &mut Vec<u32>,
    frames: u32,
    events: &[TimedParamEvent],
    chunked: &ChunkedIds,
) {
    out.clear();
    out.push(0);
    out.push(frames);
    for ev in events {
        if !is_split_event(ev, chunked) {
            continue;
        }
        let t = ev.sample_offset();
        if t > 0 && t < frames {
            out.push(t);
        }
    }
    out.sort_unstable();
    out.dedup();
}

#[must_use]
pub fn split_points(frames: u32, events: &[TimedParamEvent], chunked: &ChunkedIds) -> Vec<u32> {
    let mut pts = Vec::with_capacity(events.len() + 2);
    split_points_into(&mut pts, frames, events, chunked);
    pts
}

/// Apply one event to params (base value or mono mod amount).
pub fn apply_event(params: &dyn Params, event: TimedParamEvent) {
    match event {
        TimedParamEvent::Value { id, plain, .. } => params.set_plain(id, plain),
        TimedParamEvent::Mod { id, amount, .. } => params.set_mod(id, amount),
    }
}

/// Apply all non-split events (non-`CHUNKED`, [`TimedParamEvent::Mod`], unknown id) in order.
///
/// Call once at block start. Later events for the same id overwrite earlier ones.
pub fn apply_non_chunked(params: &dyn Params, events: &[TimedParamEvent], chunked: &ChunkedIds) {
    for ev in events {
        if !is_split_event(ev, chunked) {
            apply_event(params, *ev);
        }
    }
}

/// Apply all split events whose `sample_offset == time` (chunk boundary).
pub fn apply_at_time(
    params: &dyn Params,
    events: &[TimedParamEvent],
    time: u32,
    chunked: &ChunkedIds,
) {
    for ev in events {
        if is_split_event(ev, chunked) && ev.sample_offset() == time {
            apply_event(params, *ev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aura_params::{ParamInfo, ParamRange, ParamUnit};

    fn info(id: u32, chunked: bool) -> ParamInfo {
        ParamInfo {
            id,
            name: "p",
            short_name: "p",
            group: "",
            unit: ParamUnit::None,
            range: ParamRange::Linear { min: 0.0, max: 1.0 },
            default_plain: 0.0,
            flags: if chunked {
                ParamFlags::AUTOMATABLE | ParamFlags::CHUNKED
            } else {
                ParamFlags::AUTOMATABLE
            },
            kind: aura_params::ParamValueKind::Float,
            midi_map: None,
            midi_channel: None,
        }
    }

    #[test]
    fn split_only_chunked_mid_block() {
        let chunked = ChunkedIds::from_infos(&[info(1, true), info(2, false)]);
        let events = [
            TimedParamEvent::Value {
                sample_offset: 0,
                id: 1,
                plain: 0.5,
            },
            TimedParamEvent::Value {
                sample_offset: 64,
                id: 1,
                plain: 1.0,
            },
            TimedParamEvent::Value {
                sample_offset: 32,
                id: 2,
                plain: 0.25,
            },
        ];
        assert_eq!(split_points(128, &events, &chunked), vec![0, 64, 128]);
    }

    #[test]
    fn no_split_when_nothing_chunked() {
        let chunked = ChunkedIds::from_infos(&[info(1, false)]);
        let events = [TimedParamEvent::Value {
            sample_offset: 50,
            id: 1,
            plain: 1.0,
        }];
        assert_eq!(split_points(100, &events, &chunked), vec![0, 100]);
    }

    #[test]
    fn param_mod_never_splits_even_when_chunked() {
        let chunked = ChunkedIds::from_infos(&[info(1, true)]);
        let events = [
            TimedParamEvent::Mod {
                sample_offset: 16,
                id: 1,
                amount: 0.1,
            },
            TimedParamEvent::Mod {
                sample_offset: 48,
                id: 1,
                amount: 0.3,
            },
            TimedParamEvent::Value {
                sample_offset: 64,
                id: 1,
                plain: 1.0,
            },
        ];
        assert_eq!(split_points(128, &events, &chunked), vec![0, 64, 128]);
    }

    #[test]
    fn chunked_ids_lookup_is_by_id_not_index() {
        let infos = [info(10_007, true), info(3, false), info(42, true)];
        let chunked = ChunkedIds::from_infos(&infos);
        assert!(chunked.contains(10_007));
        assert!(chunked.contains(42));
        assert!(!chunked.contains(3));
        assert!(!chunked.contains(0));
        let value = TimedParamEvent::Value {
            sample_offset: 8,
            id: 10_007,
            plain: 1.0,
        };
        let unknown = TimedParamEvent::Value {
            sample_offset: 8,
            id: 99,
            plain: 1.0,
        };
        assert!(is_split_event(&value, &chunked));
        assert!(!is_split_event(&unknown, &chunked));
    }
}
