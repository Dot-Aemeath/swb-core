//! Steps independent slots in one persistent pool. Each split hands a
//! disjoint contiguous range of all columns to a task. The lock covers
//! the entire call, including a multi-slot reconfiguration.
use super::*;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard};

pub type DeckPair = (Vec<i64>, i64, Vec<i64>, i64);
pub struct Pool {
    n: usize,
    slots: Mutex<Vec<Slot>>,
    workers: Option<rayon::ThreadPool>,
}

/// Bound scheduling overhead while leaving enough work to steal when
/// a few rows have long chains of triggered effects.
pub(super) fn task_count(len: usize, workers: usize) -> usize {
    const TASKS_PER_WORKER: usize = 16;
    len.min(workers.saturating_mul(TASKS_PER_WORKER))
}

pub(super) fn partition(n: usize, parts: usize) -> (usize, usize) {
    let left = parts / 2;
    (left, n * left / parts)
}

fn dispatch(slots: &mut [Slot], buffers: Bufs<'_>, updates: Option<Step<'_>>, stride: u64, parts: usize) {
    if parts <= 1 {
        buffers.write(slots, updates, stride);
        return;
    }
    let (left, cut) = partition(slots.len(), parts);
    let (a, b) = slots.split_at_mut(cut);
    let (dest_a, dest_b) = buffers.split(cut);
    let (in_a, in_b) = updates.map(|v| v.split(cut)).unzip();
    rayon::join(|| dispatch(a, dest_a, in_a, stride, left), || dispatch(b, dest_b, in_b, stride, parts - left));
}

impl Pool {
    pub const POISONED: &'static str = "BatchEnv slot lock poisoned after worker panic; recreate the batch";

    fn lock(&self) -> Result<MutexGuard<'_, Vec<Slot>>, String> {
        self.slots.lock().map_err(|_| Self::POISONED.to_owned())
    }

    fn workers(n: usize, threads: usize) -> Result<Option<rayon::ThreadPool>, String> {
        let threads = threads.min(n);
        if threads <= 1 {
            return Ok(None);
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|id| format!("swb-core-{id}"))
            .build()
            .map(Some)
            .map_err(|e| format!("could not create BatchEnv workers: {e}"))
    }

    /// Convenience constructor for callers that accept a serial fallback.
    /// Use `try_new` to require all requested workers.
    pub fn new(slots: Vec<Slot>, threads: usize) -> Self {
        let n = slots.len();
        let workers = Self::workers(n, threads).unwrap_or_default();
        Self { n, slots: Mutex::new(slots), workers }
    }

    pub fn try_new(slots: Vec<Slot>, threads: usize) -> Result<Self, String> {
        let n = slots.len();
        let workers = Self::workers(n, threads)?;
        Ok(Self { n, slots: Mutex::new(slots), workers })
    }

    pub fn threads(&self) -> usize {
        self.workers.as_ref().map_or(self.n.min(1), rayon::ThreadPool::current_num_threads)
    }
    pub fn len(&self) -> usize {
        self.n
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    fn run(&self, range: Range<usize>, outputs: Bufs<'_>, step: Option<Step<'_>>) -> Result<(), String> {
        if range.start > range.end || range.end > self.n {
            return Err("invalid slice [start..end)".into());
        }
        let len = range.len();
        if let Some(inputs) = &step {
            inputs.validate(len)?;
            if outputs.players.is_none() {
                return Err("step requires decision_player".into());
            }
        }
        outputs.validate(len)?;
        if len == 0 {
            return Ok(());
        }
        let mut guard = self.lock()?;
        let slots = &mut guard[range];
        let stride = self.n as u64;
        if let Some(workers) = &self.workers {
            // Use multiple tasks per worker so one long resolution cannot
            // strand the other threads. Small slices still use every lane.
            let parts = task_count(len, workers.current_num_threads());
            workers.install(|| dispatch(slots, outputs, step, stride, parts));
        } else {
            outputs.write(slots, step, stride);
        }
        Ok(())
    }

    /// The output slice starts at row zero even for a nonzero slot range.
    /// Failures validating an input or output column never mutate any slot.
    pub fn reset(&self, range: Range<usize>, outputs: Bufs<'_>) -> Result<(), String> {
        self.run(range, outputs, None)
    }

    /// Done rows contain the reward of the previous episode and the
    /// observation, mask and decision player of the next one.
    pub fn step(&self, range: Range<usize>, outputs: Bufs<'_>, step: Step<'_>) -> Result<(), String> {
        self.run(range, outputs, Some(step))
    }

    /// Keep the read lock outside the unwind boundary. A failing visitor
    /// cannot leave partially updated slots or poison the batch.
    pub fn with_slot<T>(&self, i: usize, f: impl FnOnce(&Slot) -> T) -> Result<Option<T>, String> {
        let slots = self.lock()?;
        crate::engine::guard(|| slots.get(i).map(f)).map_err(|e| e.to_string())
    }

    pub fn each_slot(&self, f: impl FnMut(&Slot)) -> Result<(), String> {
        let slots = self.lock()?;
        crate::engine::guard(|| slots.iter().for_each(f)).map_err(|e| e.to_string())
    }

    pub fn reconfigure_slot(
        &self,
        i: usize,
        deck_a: Vec<Card>,
        class_a: i64,
        deck_b: Vec<Card>,
        class_b: i64,
        seed: u64,
    ) -> Result<bool, String> {
        if i >= self.n {
            return Ok(false);
        }
        let env = Env::new(deck_a, class_a, deck_b, class_b, seed);
        self.lock()?[i].replace(env, seed);
        Ok(true)
    }

    /// Atomically validate and replace decks/seeds for a batch of slots.
    /// If any index is out of range, duplicated, or any deck fails constructed
    /// validation, no slot is modified.
    pub fn reconfigure_slots(&self, indices: &[usize], pairs: &[DeckPair], seeds: &[u64]) -> Result<(), String> {
        if indices.len() != pairs.len() || indices.len() != seeds.len() {
            return Err("indices, pairs, and seeds must have equal length".into());
        }
        let mut seen = std::collections::HashSet::with_capacity(indices.len());
        let mut prepared = Vec::with_capacity(indices.len());
        for ((&idx, (a, ca, b, cb)), &seed) in indices.iter().zip(pairs).zip(seeds) {
            if idx >= self.n {
                return Err(format!("slot index {idx} out of range"));
            }
            if !seen.insert(idx) {
                return Err(format!("duplicate slot index {idx}"));
            }
            let da = crate::env::validate_constructed_deck(a, *ca)?;
            let db = crate::env::validate_constructed_deck(b, *cb)?;
            prepared.push((idx, Env::new(da, *ca, db, *cb, seed), seed));
        }
        let mut slots = self.lock()?;
        for (idx, env, seed) in prepared {
            slots[idx].replace(env, seed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poisoned_mutation_lock_fails_closed() {
        let pool = Pool::try_new(vec![], 2).unwrap();
        assert!(crate::engine::guard(|| {
            let _held = pool.lock().unwrap();
            panic!("test interrupted writer");
        })
        .is_err());
        assert_eq!(pool.with_slot(0, |_| ()), Err(Pool::POISONED.to_string()));
        assert_eq!(pool.each_slot(|_| ()), Err(Pool::POISONED.to_string()));
        assert_eq!(pool.reconfigure_slots(&[], &[], &[]), Err(Pool::POISONED.to_string()));
    }
}
