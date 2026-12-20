//! How far along the Z axis the wallpaper is. It stands still until triggered.

use std::time::{Duration, Instant};

/// Time taken to get up to speed and to come to rest.
const EASE: f32 = 0.25;

#[derive(Default)]
pub struct Motion {
    pub z: f64,
    /// Start and end of the current burst of movement.
    burst: Option<(Instant, Instant)>,
    last: Option<Instant>,
}

impl Motion {
    pub fn moving(&self) -> bool {
        self.burst.is_some()
    }

    /// Moves for `length` from now; a burst already under way is extended.
    pub fn trigger(&mut self, now: Instant, length: Duration) {
        let end = now + length;
        match &mut self.burst {
            Some((_, old)) => *old = (*old).max(end),
            None => {
                self.burst = Some((now, end));
                self.last = Some(now);
            }
        }
    }

    /// Advances to `now` at up to `speed` units per second.
    pub fn step(&mut self, now: Instant, speed: f32) {
        let (Some((start, end)), Some(last)) = (self.burst, self.last) else {
            return;
        };
        let until = now.min(end);
        let elapsed = until.saturating_duration_since(last).as_secs_f32();
        let ease_in = (until - start).as_secs_f32() / EASE;
        let ease_out = (end - until).as_secs_f32() / EASE;
        // Never quite zero, so that a very short burst still moves.
        let pace = ease_in.min(ease_out).clamp(0.2, 1.0);
        // The noise repeats every 256 units.
        self.z = (self.z + (speed * pace * elapsed) as f64).rem_euclid(256.);
        self.last = Some(now);
        if now >= end {
            self.burst = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_only_during_a_burst() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut motion = Motion::default();
        motion.step(at(500), 1.0);
        assert_eq!((motion.z, motion.moving()), (0.0, false));

        motion.trigger(at(1000), Duration::from_millis(1000));
        for ms in (1033..=2200).step_by(33) {
            motion.step(at(ms), 1.0);
        }
        assert!(!motion.moving());
        assert!(motion.z > 0.6 && motion.z <= 1.0, "{}", motion.z);

        let resting = motion.z;
        motion.step(at(9000), 1.0);
        assert_eq!(motion.z, resting);
    }
}
