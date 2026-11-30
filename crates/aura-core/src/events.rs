//! GUI → audio-thread param event queue.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const CAPACITY: usize = 4096;

/// Param event from the editor toward the host (gestures mark automation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamEvent {
    GestureBegin(u32),
    Value { id: u32, plain: f64 },
    GestureEnd(u32),
}

/// SPSC storage; callers must serialize each side independently.
struct EventRing {
    slots: Box<[UnsafeCell<MaybeUninit<ParamEvent>>]>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

// SAFETY: Slot access requires the push/pop side-exclusivity contracts below.
// Release/acquire indices transfer initialized slots to the consumer and return
// consumed slots to the producer. Readers never inspect unpublished slots.
unsafe impl Sync for EventRing {}

impl EventRing {
    fn new(capacity: usize) -> Self {
        Self {
            slots: (0..=capacity)
                .map(|_| UnsafeCell::new(MaybeUninit::uninit()))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    fn next(&self, index: usize) -> usize {
        if index + 1 == self.slots.len() {
            0
        } else {
            index + 1
        }
    }

    /// Caller must exclude every other producer until this call returns.
    unsafe fn push(&self, event: ParamEvent) -> Result<(), ParamEvent> {
        let tail = self.tail.load(Ordering::Relaxed);
        let next = self.next(tail);
        if next == self.head.load(Ordering::Acquire) {
            return Err(event);
        }
        // SAFETY: The serialized producer owns this unpublished slot; acquiring
        // head guarantees the previous consumer has completed any read of it.
        unsafe { (*self.slots[tail].get()).write(event) };
        self.tail.store(next, Ordering::Release);
        Ok(())
    }

    /// Caller must exclude every other consumer until this call returns.
    unsafe fn pop(&self) -> Option<ParamEvent> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: Acquiring tail guarantees this slot was initialized. The
        // serialized consumer owns it until publishing the next head below.
        let event = unsafe { (*self.slots[head].get()).assume_init_read() };
        self.head.store(self.next(head), Ordering::Release);
        Some(event)
    }

    fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        if tail >= head {
            tail - head
        } else {
            self.slots.len() - head + tail
        }
    }

    fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == self.tail.load(Ordering::Acquire)
    }
}

/// GUI → audio-thread param event queue.
///
/// Editor (`push`, GUI thread) → format wrapper ([`Self::drain_with`] in
/// `process` / `flush`, audio thread) → host automation events.
///
/// Producers serialize on a GUI-only mutex. Consumers serialize without waiting;
/// a concurrent or reentrant drain returns immediately. The audio thread never
/// takes a mutex, allocates, or frees storage. Each drain has a fixed work budget.
///
/// The FIFO holds 4096 events. Saturation permanently switches this queue to
/// coalescing updates for IDs registered with [`Self::with_params`]. Recovery
/// preserves their latest value and desired gesture state, balancing gestures
/// already delivered to the host. Unknown IDs cannot recover overflowed events.
/// Construct a new queue to restore FIFO delivery after saturation.
pub struct ParamEventQueue {
    events: EventRing,
    retry: EventRing,
    producer: Mutex<()>,
    consuming: AtomicBool,
    coalescing: AtomicBool,
    recovery: Vec<Recovery>,
}

struct Recovery {
    id: u32,
    value: AtomicU64,
    has_value: AtomicBool,
    desired_gesture: AtomicBool,
    had_gesture: AtomicBool,
    dirty: AtomicBool,
    observed_gesture: AtomicBool,
    observed_value: AtomicU64,
    has_observed_value: AtomicBool,
}

struct ConsumerGuard<'a>(&'a AtomicBool);

impl Drop for ConsumerGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Default for ParamEventQueue {
    fn default() -> Self {
        Self::with_params([])
    }
}

impl ParamEventQueue {
    /// Prepare FIFO and overflow recovery storage, outside the audio callback.
    #[must_use]
    pub fn with_params(ids: impl IntoIterator<Item = u32>) -> Self {
        let mut ids: Vec<_> = ids.into_iter().collect();
        ids.sort_unstable();
        ids.dedup();
        Self {
            events: EventRing::new(CAPACITY),
            retry: EventRing::new(1),
            producer: Mutex::new(()),
            consuming: AtomicBool::new(false),
            coalescing: AtomicBool::new(false),
            recovery: ids
                .into_iter()
                .map(|id| Recovery {
                    id,
                    value: AtomicU64::new(0),
                    has_value: AtomicBool::new(false),
                    desired_gesture: AtomicBool::new(false),
                    had_gesture: AtomicBool::new(false),
                    dirty: AtomicBool::new(false),
                    observed_gesture: AtomicBool::new(false),
                    observed_value: AtomicU64::new(0),
                    has_observed_value: AtomicBool::new(false),
                })
                .collect(),
        }
    }

    fn recovery_for(&self, event: ParamEvent) -> Option<&Recovery> {
        let id = match event {
            ParamEvent::GestureBegin(id)
            | ParamEvent::GestureEnd(id)
            | ParamEvent::Value { id, .. } => id,
        };
        self.recovery
            .binary_search_by_key(&id, |recovery| recovery.id)
            .ok()
            .map(|index| &self.recovery[index])
    }

    /// Submit an editor event. This producer method is not realtime-safe.
    pub fn push(&self, event: ParamEvent) {
        let _producer = self
            .producer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let recovery = self.recovery_for(event);
        if let Some(recovery) = recovery {
            match event {
                ParamEvent::GestureBegin(_) => {
                    recovery.had_gesture.store(true, Ordering::Release);
                    recovery.desired_gesture.store(true, Ordering::Release);
                }
                ParamEvent::GestureEnd(_) => {
                    recovery.desired_gesture.store(false, Ordering::Release);
                }
                ParamEvent::Value { plain, .. } => {
                    recovery.value.store(plain.to_bits(), Ordering::Release);
                    recovery.has_value.store(true, Ordering::Release);
                }
            }
        }
        // SAFETY: The GUI producer mutex serializes all FIFO writers.
        if !self.coalescing.load(Ordering::Acquire) && unsafe { self.events.push(event) }.is_ok() {
            return;
        }
        self.coalescing.store(true, Ordering::Release);
        if let Some(recovery) = recovery {
            recovery.dirty.store(true, Ordering::Release);
        }
    }

    fn emit(&self, event: ParamEvent, emit: &mut impl FnMut(ParamEvent) -> bool) -> bool {
        if !emit(event) {
            // SAFETY: Only the serialized drain consumer accesses the retry ring.
            let _ = unsafe { self.retry.push(event) };
            return false;
        }
        if let Some(recovery) = self.recovery_for(event) {
            match event {
                ParamEvent::GestureBegin(_) => {
                    recovery.observed_gesture.store(true, Ordering::Relaxed);
                }
                ParamEvent::GestureEnd(_) => {
                    recovery.observed_gesture.store(false, Ordering::Relaxed);
                }
                ParamEvent::Value { plain, .. } => {
                    recovery
                        .observed_value
                        .store(plain.to_bits(), Ordering::Relaxed);
                    recovery.has_observed_value.store(true, Ordering::Relaxed);
                }
            }
        }
        true
    }

    /// Offer pending events oldest first, retaining the first rejected event.
    /// Work is bounded by one retry, the FIFO snapshot, and three events per ID.
    /// This method never allocates, deallocates, or waits for another thread.
    pub fn drain_with(&self, mut emit: impl FnMut(ParamEvent) -> bool) {
        if self
            .consuming
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let _consumer = ConsumerGuard(&self.consuming);
        // SAFETY: The consuming guard serializes all retry readers and writers.
        if let Some(event) = unsafe { self.retry.pop() }
            && !self.emit(event, &mut emit)
        {
            return;
        }
        let budget = self.events.len();
        for _ in 0..budget {
            // SAFETY: The consuming guard serializes all FIFO readers.
            let Some(event) = (unsafe { self.events.pop() }) else {
                break;
            };
            if !self.emit(event, &mut emit) {
                return;
            }
        }
        // Observing the one-way transition first guarantees no producer can
        // enqueue a FIFO event after the emptiness check.
        if !self.coalescing.load(Ordering::Acquire) || !self.events.is_empty() {
            return;
        }
        for recovery in &self.recovery {
            // Clear before reading: concurrent producer updates remain dirty
            // and are revisited on the next bounded pass.
            if !recovery.dirty.swap(false, Ordering::AcqRel) {
                continue;
            }
            let desired = recovery.desired_gesture.load(Ordering::Acquire);
            let has_value = recovery.has_value.load(Ordering::Acquire);
            let value = recovery.value.load(Ordering::Acquire);
            let changed = has_value
                && (!recovery.has_observed_value.load(Ordering::Relaxed)
                    || recovery.observed_value.load(Ordering::Relaxed) != value);
            let observed = recovery.observed_gesture.load(Ordering::Relaxed);
            let begin =
                !observed && (desired || (changed && recovery.had_gesture.load(Ordering::Acquire)));
            let mut deliver = |event| {
                if self.emit(event, &mut emit) {
                    true
                } else {
                    recovery.dirty.store(true, Ordering::Release);
                    false
                }
            };
            if begin && !deliver(ParamEvent::GestureBegin(recovery.id)) {
                return;
            }
            if changed
                && !deliver(ParamEvent::Value {
                    id: recovery.id,
                    plain: f64::from_bits(value),
                })
            {
                return;
            }
            if !desired && (observed || begin) && !deliver(ParamEvent::GestureEnd(recovery.id)) {
                return;
            }
        }
    }

    /// Whether FIFO, retry, or coalesced events still need delivery.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.retry.is_empty()
            || !self.events.is_empty()
            || self
                .recovery
                .iter()
                .any(|slot| slot.dirty.load(Ordering::Acquire))
    }

    /// Take a bounded snapshot of pending events. Allocates; use outside realtime code.
    pub fn drain(&self) -> Vec<ParamEvent> {
        let mut events = Vec::new();
        self.drain_with(|event| {
            events.push(event);
            true
        });
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumer_ignores_written_slot_until_producer_publishes_tail() {
        let ring = EventRing::new(2);
        let event = ParamEvent::Value { id: 1, plain: 0.75 };
        // SAFETY: This test is the sole producer. Deliberately pause the push
        // between initializing its slot and publishing the committed tail.
        unsafe { (*ring.slots[0].get()).write(event) };
        assert_eq!(ring.len(), 0);
        // SAFETY: This test is the sole consumer. An unpublished producer slot
        // must appear empty immediately, without waiting for that producer.
        assert_eq!(unsafe { ring.pop() }, None);
        ring.tail.store(1, Ordering::Release);
        // SAFETY: This test remains the sole consumer.
        assert_eq!(unsafe { ring.pop() }, Some(event));
    }

    #[test]
    fn ring_reuses_capacity_through_wraparound() {
        let ring = EventRing::new(2);
        for _ in 0..4 {
            // SAFETY: This test is the sole producer and consumer.
            unsafe {
                assert_eq!(ring.push(ParamEvent::GestureBegin(1)), Ok(()));
                assert_eq!(ring.push(ParamEvent::GestureEnd(1)), Ok(()));
                assert_eq!(
                    ring.push(ParamEvent::GestureBegin(2)),
                    Err(ParamEvent::GestureBegin(2))
                );
                assert_eq!(ring.len(), 2);
                assert_eq!(ring.pop(), Some(ParamEvent::GestureBegin(1)));
                assert_eq!(ring.pop(), Some(ParamEvent::GestureEnd(1)));
                assert_eq!(ring.pop(), None);
            }
        }
    }

    #[test]
    fn rejected_event_retries_before_later_events() {
        let q = ParamEventQueue::with_params([1]);
        q.push(ParamEvent::GestureBegin(1));
        q.push(ParamEvent::Value { id: 1, plain: 0.5 });
        q.push(ParamEvent::GestureEnd(1));
        let mut accepted = Vec::new();
        q.drain_with(|event| {
            if matches!(event, ParamEvent::Value { .. }) {
                return false;
            }
            accepted.push(event);
            true
        });
        assert_eq!(accepted, [ParamEvent::GestureBegin(1)]);
        assert_eq!(
            q.drain(),
            [
                ParamEvent::Value { id: 1, plain: 0.5 },
                ParamEvent::GestureEnd(1)
            ]
        );
        assert_eq!(q.drain(), []);
    }

    #[test]
    fn concurrent_production_converges_to_final_value_and_balanced_gesture() {
        let q = ParamEventQueue::with_params([1]);
        let mut gesture = false;
        let mut last_value = None;
        let mut emit = |event| {
            match event {
                ParamEvent::GestureBegin(_) => {
                    assert!(!gesture);
                    gesture = true;
                }
                ParamEvent::GestureEnd(_) => {
                    assert!(gesture);
                    gesture = false;
                }
                ParamEvent::Value { plain, .. } => last_value = Some(plain),
            }
            true
        };
        std::thread::scope(|scope| {
            let producer = scope.spawn(|| {
                q.push(ParamEvent::GestureBegin(1));
                for value in 0..20_000 {
                    q.push(ParamEvent::Value {
                        id: 1,
                        plain: f64::from(value),
                    });
                }
                q.push(ParamEvent::GestureEnd(1));
            });
            for _ in 0..100 {
                q.drain_with(&mut emit);
            }
            producer.join().unwrap();
        });
        q.drain_with(&mut emit);
        assert!(!gesture);
        assert_eq!(last_value, Some(19_999.0));
    }

    #[test]
    fn reentrant_consumer_returns_without_stealing_events() {
        let q = ParamEventQueue::default();
        q.push(ParamEvent::GestureBegin(1));
        q.push(ParamEvent::GestureEnd(1));
        let mut count = 0;
        q.drain_with(|_| {
            q.drain_with(|_| panic!("reentrant consumer stole an event"));
            count += 1;
            true
        });
        assert_eq!(count, 2);
    }

    #[test]
    fn overflow_preserves_latest_value_and_closes_gesture() {
        let q = ParamEventQueue::with_params([1]);
        q.push(ParamEvent::GestureBegin(1));
        for value in 0..5000 {
            q.push(ParamEvent::Value {
                id: 1,
                plain: f64::from(value),
            });
        }
        q.push(ParamEvent::GestureEnd(1));
        let events = q.drain();
        assert_eq!(events.first(), Some(&ParamEvent::GestureBegin(1)));
        assert_eq!(
            events[events.len() - 2..],
            [
                ParamEvent::Value {
                    id: 1,
                    plain: 4999.0
                },
                ParamEvent::GestureEnd(1)
            ]
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ParamEvent::GestureBegin(_)))
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ParamEvent::GestureEnd(_)))
                .count(),
            1
        );
        assert_eq!(q.drain(), []);
        q.push(ParamEvent::GestureBegin(1));
        q.push(ParamEvent::Value { id: 1, plain: 42.0 });
        q.push(ParamEvent::GestureEnd(1));
        assert_eq!(
            q.drain(),
            [
                ParamEvent::GestureBegin(1),
                ParamEvent::Value { id: 1, plain: 42.0 },
                ParamEvent::GestureEnd(1)
            ]
        );
    }

    #[test]
    fn recovery_rejection_retries_and_preserves_closed_gesture() {
        let q = ParamEventQueue::with_params([1]);
        for _ in 0..5000 {
            q.push(ParamEvent::Value { id: 2, plain: 0.0 });
        }
        q.drain();
        q.push(ParamEvent::GestureBegin(1));
        q.push(ParamEvent::Value { id: 1, plain: 0.75 });
        q.push(ParamEvent::GestureEnd(1));
        let mut accepted = Vec::new();
        q.drain_with(|event| {
            if matches!(event, ParamEvent::Value { .. }) {
                return false;
            }
            accepted.push(event);
            true
        });
        assert_eq!(accepted, [ParamEvent::GestureBegin(1)]);
        let rest = q.drain();
        assert_eq!(
            rest.first(),
            Some(&ParamEvent::Value { id: 1, plain: 0.75 })
        );
        assert_eq!(rest.last(), Some(&ParamEvent::GestureEnd(1)));
        assert!(
            !rest
                .iter()
                .any(|event| matches!(event, ParamEvent::GestureBegin(_)))
        );
    }

    #[test]
    fn drain_fifo_oldest_first() {
        let q = ParamEventQueue::default();
        q.push(ParamEvent::GestureBegin(1));
        q.push(ParamEvent::Value { id: 1, plain: 0.5 });
        q.push(ParamEvent::GestureEnd(1));
        assert_eq!(
            q.drain(),
            [
                ParamEvent::GestureBegin(1),
                ParamEvent::Value { id: 1, plain: 0.5 },
                ParamEvent::GestureEnd(1),
            ]
        );
        assert_eq!(q.drain().len(), 0);
    }
}
