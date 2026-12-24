use std::sync::Mutex;
use std::time::{Duration, Instant};

use tuck_core::progress::{describe_time_left, TimeLeft};

#[uniffi::export(callback_interface)]
pub trait FfiProgress: Send + Sync {
    fn start_phase(&self, phase: String, total_bytes: u64);
    fn advance(&self, bytes: u64);
    fn finish_phase(&self);
    /// The file being worked on, a few times a second at most. `number` counts
    /// from 1 within the current phase.
    fn file(&self, name: String, number: u64, total: u64);
    /// This file has been copied. The copy is checked later.
    fn copied(&self, path: String);
    /// Asked often: true stops the operation, which cleans up after itself.
    fn is_cancelled(&self) -> bool;
    /// A fresh estimate, already worded for people: "about 1 min 30 sec left".
    fn time_left(&self, text: String);
}

/// Bridge that implements tuck-core's Progress trait by delegating to an FfiProgress callback.
pub(crate) struct ProgressBridge {
    inner: Box<dyn FfiProgress>,
    estimate: Mutex<(TimeLeft, Instant)>,
    named: Mutex<Named>,
}

#[derive(Default)]
struct Named {
    number: u64,
    total: u64,
    told: Option<Instant>,
}

impl ProgressBridge {
    pub fn new(inner: Box<dyn FfiProgress>) -> Self {
        Self { inner, estimate: Mutex::new((TimeLeft::default(), Instant::now())), named: Mutex::default() }
    }
}

impl tuck_core::progress::Progress for ProgressBridge {
    fn start_phase(&self, phase: &str, total_bytes: u64) {
        self.estimate.lock().unwrap().0.start_phase(phase, total_bytes, Instant::now());
        self.inner.start_phase(phase.to_string(), total_bytes);
    }

    fn advance(&self, bytes: u64) {
        self.inner.advance(bytes);
        let now = Instant::now();
        let mut estimate = self.estimate.lock().unwrap();
        let left = estimate.0.advance(bytes, now);
        // Once a second, so the words don't flicker.
        if let (Some(seconds), true) = (left, now.duration_since(estimate.1) >= Duration::from_secs(1)) {
            estimate.1 = now;
            self.inner.time_left(describe_time_left(seconds));
        }
    }

    fn files(&self, count: usize) {
        self.estimate.lock().unwrap().0.files(count);
        *self.named.lock().unwrap() = Named { total: count as u64, ..Default::default() };
    }

    fn file(&self, name: &str) {
        self.estimate.lock().unwrap().0.file();
        let now = Instant::now();
        let mut named = self.named.lock().unwrap();
        named.number += 1;
        if named.told.is_some_and(|last| now.duration_since(last) < Duration::from_millis(250)) {
            return;
        }
        named.told = Some(now);
        self.inner.file(name.to_string(), named.number, named.total);
    }

    fn copied(&self, source: &std::path::Path) {
        self.inner.copied(source.to_string_lossy().into_owned());
    }

    fn cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }

    fn finish_phase(&self) {
        self.inner.finish_phase();
    }
}
