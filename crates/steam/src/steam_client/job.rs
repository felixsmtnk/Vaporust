//! The course of a long operation: how far it has got, and the wish to stop it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};

/// What an operation is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Phase {
    #[default]
    Preparing,
    Downloading,
    Verifying,
    Moving,
}

/// Shared between an operation and the one who watches it.
#[derive(Debug, Default)]
pub struct Job {
    /// Set from outside to stop.
    pub abort: Arc<AtomicBool>,
    phase: AtomicU8,
    done: AtomicU64,
    reused: AtomicU64,
    total: AtomicU64,
}

impl Job {
    pub fn new(abort: Arc<AtomicBool>) -> Self {
        Self { abort, ..Default::default() }
    }

    pub fn phase(&self) -> Phase {
        [Phase::Preparing, Phase::Downloading, Phase::Verifying, Phase::Moving][usize::from(self.phase.load(Relaxed)) % 4]
    }

    /// Bytes that are ready.
    pub fn done(&self) -> u64 {
        self.done.load(Relaxed)
    }

    /// Those of them that came over the network.
    pub fn fetched(&self) -> u64 {
        self.done().saturating_sub(self.reused.load(Relaxed))
    }

    /// Bytes in all, 0 - not known yet.
    pub fn total(&self) -> u64 {
        self.total.load(Relaxed)
    }

    pub fn aborted(&self) -> bool {
        self.abort.load(Relaxed)
    }

    pub(crate) fn begin(&self, phase: Phase, total: u64) {
        self.done.store(0, Relaxed);
        self.reused.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.phase.store(phase as u8, Relaxed);
    }

    /// Count `bytes`; `reused` ones were on the disk already.
    pub(crate) fn add(&self, bytes: u64, reused: bool) {
        self.done.fetch_add(bytes, Relaxed);
        if reused {
            self.reused.fetch_add(bytes, Relaxed);
        }
    }

    /// The size of a part turned out to be `real` instead of `guess`.
    pub(crate) fn correct(&self, guess: u64, real: u64) {
        self.total.fetch_add(real.wrapping_sub(guess), Relaxed);
    }

    pub(crate) fn set_done(&self, bytes: u64) {
        self.done.store(bytes, Relaxed);
    }

    /// The counters as they are, to go back to if a try fails.
    pub(crate) fn mark(&self) -> (u64, u64) {
        (self.done(), self.reused.load(Relaxed))
    }

    pub(crate) fn rewind(&self, mark: (u64, u64)) {
        self.done.store(mark.0, Relaxed);
        self.reused.store(mark.1, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_goes_back() {
        let job = Job::default();
        assert_eq!(job.phase(), Phase::Preparing);
        job.begin(Phase::Verifying, 100);
        job.add(30, true);
        let mark = job.mark();
        job.add(20, false);
        assert_eq!((job.phase(), job.done(), job.fetched(), job.total()), (Phase::Verifying, 50, 20, 100));
        job.rewind(mark);
        assert_eq!((job.done(), job.fetched()), (30, 0));
        job.correct(40, 10);
        assert_eq!(job.total(), 70);
        job.begin(Phase::Moving, 5);
        assert_eq!((job.phase(), job.done()), (Phase::Moving, 0));
    }
}
