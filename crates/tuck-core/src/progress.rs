use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Trait for reporting progress of long-running operations.
/// All methods take `&self` — implementations should use interior mutability.
pub trait Progress {
    /// A new phase of the operation is starting (e.g. "Hashing source", "Copying").
    fn start_phase(&self, phase: &str, total_bytes: u64);
    /// Advance progress by the given number of bytes.
    fn advance(&self, bytes: u64);
    /// How many files the phase that just started will go through.
    fn files(&self, _count: usize) {}
    /// Work has started on this file. Several can be in progress at once.
    fn file(&self, _name: &str) {}
    /// This file has been copied. The copy is checked later.
    fn copied(&self, _source: &std::path::Path) {}
    /// Asked often. True makes the operation stop and clean up after itself.
    fn cancelled(&self) -> bool {
        false
    }
    /// The current phase has finished.
    fn finish_phase(&self);
}

/// Seconds of recent history used to judge the current speed.
const WINDOW: Duration = Duration::from_secs(4);
/// Opening and closing a file takes about as long as copying this many bytes.
/// Without it, a folder of tiny files looks far slower than it is.
const PER_FILE: u64 = 100_000;

/// Works out how long is left from how fast things have been going lately, so
/// the answer goes up when the drive slows down and down when it speeds up.
#[derive(Default)]
pub struct TimeLeft {
    total: u64,
    done: u64,
    /// Bytes still to be read again in a checking phase after this one.
    later: u64,
    recent: VecDeque<(Instant, u64)>,
}

impl TimeLeft {
    pub fn start_phase(&mut self, phase: &str, total_bytes: u64, now: Instant) {
        // Copying and restoring are both followed by a check of the same files.
        let checked_after = matches!(phase, "Copying to drive" | "Restoring files" | "Checking the original");
        *self = TimeLeft {
            total: total_bytes,
            later: if checked_after { total_bytes } else { 0 },
            ..Default::default()
        };
        self.recent.push_back((now, 0));
    }

    /// Call right after `start_phase`.
    pub fn files(&mut self, count: usize) {
        let extra = count as u64 * PER_FILE;
        self.total += extra;
        if self.later > 0 {
            self.later += extra;
        }
    }

    /// Work has started on one more file.
    pub fn file(&mut self) {
        self.done += PER_FILE;
    }

    /// Returns the seconds left, or None while it is too early to tell.
    pub fn advance(&mut self, bytes: u64, now: Instant) -> Option<u64> {
        self.done += bytes;
        // A few samples a second are enough, however small the files are.
        let newest = self.recent.back()?.0;
        if self.recent.len() < 2 || now.duration_since(newest) >= Duration::from_millis(200) {
            self.recent.push_back((now, self.done));
        }
        while self.recent.len() > 2 && now.duration_since(self.recent[1].0) >= WINDOW {
            self.recent.pop_front();
        }
        let (since, before) = *self.recent.front()?;
        let seconds = now.duration_since(since).as_secs_f64();
        let moved = self.done.saturating_sub(before);
        if seconds < 1.0 || moved == 0 {
            return None;
        }
        let left = self.total.saturating_sub(self.done) + self.later;
        Some((left as f64 * seconds / moved as f64).ceil() as u64)
    }
}

/// "about 1 min 30 sec left". Rounded, because it is only an estimate.
pub fn describe_time_left(seconds: u64) -> String {
    match seconds {
        0..=5 => "a few seconds left".into(),
        6..=55 => format!("about {} sec left", seconds.div_ceil(5) * 5),
        56..=570 => {
            let rounded = seconds.div_ceil(10) * 10;
            match (rounded / 60, rounded % 60) {
                (0, s) => format!("about {s} sec left"),
                (m, 0) => format!("about {m} min left"),
                (m, s) => format!("about {m} min {s} sec left"),
            }
        }
        571..=3540 => format!("about {} min left", seconds.div_ceil(60)),
        _ => {
            let minutes = seconds.div_ceil(300) * 5;
            format!("about {} hr {} min left", minutes / 60, minutes % 60)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    /// Moves `gb` at a steady speed, reporting 10 times a second.
    fn run(t: &mut TimeLeft, now: &mut Instant, bytes: u64, per_second: u64) -> Option<u64> {
        let mut last = None;
        for _ in 0..(bytes * 10 / per_second) {
            *now += Duration::from_millis(100);
            last = t.advance(per_second / 10, *now);
        }
        last
    }

    #[test]
    fn test_estimate_follows_the_speed() {
        let mut t = TimeLeft::default();
        let mut now = Instant::now();
        t.start_phase("Verifying copy", 100 * GB, now);
        assert_eq!(t.advance(1, now), None, "too early to tell");
        let fast = run(&mut t, &mut now, 10 * GB, GB).unwrap();
        assert!((85..=95).contains(&fast), "{fast}");
        // The drive gets hot and drops to half speed: the estimate goes up.
        let slow = run(&mut t, &mut now, 5 * GB, GB / 2).unwrap();
        assert!((160..=180).contains(&slow), "{slow}");
        // It recovers: the estimate comes back down.
        let again = run(&mut t, &mut now, 10 * GB, GB).unwrap();
        assert!((70..=80).contains(&again), "{again}");
    }

    #[test]
    fn test_copying_counts_the_check_that_follows() {
        let mut t = TimeLeft::default();
        let mut now = Instant::now();
        t.start_phase("Copying to drive", 10 * GB, now);
        let left = run(&mut t, &mut now, 5 * GB, GB).unwrap();
        assert!((14..=16).contains(&left), "{left}");
    }

    #[test]
    fn test_tiny_files_before_a_big_one() {
        // 10,000 files of 1 KB at 5,000 a second, then 1 GB at 500 MB a second.
        let mut t = TimeLeft::default();
        let mut now = Instant::now();
        t.start_phase("Verifying copy", GB + 10_000_000, now);
        t.files(10_001);
        let mut left = None;
        for _ in 0..5_000 {
            now += Duration::from_micros(200);
            t.file();
            left = t.advance(1_000, now);
        }
        // 3 seconds are really left. Counting bytes alone would say 200.
        assert!((2..=5).contains(&left.unwrap()), "{left:?}");
    }

    #[test]
    fn test_describe_time_left() {
        for (s, text) in [(3, "a few seconds left"), (42, "about 45 sec left"), (58, "about 1 min left"),
                          (88, "about 1 min 30 sec left"), (120, "about 2 min left"), (1000, "about 17 min left"),
                          (4000, "about 1 hr 10 min left")] {
            assert_eq!(describe_time_left(s), text);
        }
    }
}
