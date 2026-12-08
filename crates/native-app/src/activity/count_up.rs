//! `useCountUp` (`features/activity/useCountUp.ts`): the time exhibit's total
//! counts up from 0 to its target over 900 ms, ease-out. A change of target
//! restarts it; reduced motion or a target of 0 or less shows the target.

use std::time::{Duration, Instant};

use gpui::Window;

const DURATION: Duration = Duration::from_millis(900);

/// `easeOut`.
fn ease_out(progress: f64) -> f64 {
    1. - (1. - progress).powi(3)
}

/// The value at `progress` (0..=1) of a count to `target`, rounded to
/// `decimals` places.
fn value_at(target: f64, progress: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (target * ease_out(progress.clamp(0., 1.)) * factor).round() / factor
}

/// The animation's state, kept by the page across frames.
#[derive(Default)]
pub struct CountUp {
    target: Option<f64>,
    started: Option<Instant>,
}

impl CountUp {
    /// The number to draw now. Requests the next frame while it counts.
    pub fn value(
        &mut self,
        target: f64,
        decimals: i32,
        reduce_motion: bool,
        window: &mut Window,
    ) -> f64 {
        let factor = 10f64.powi(decimals);
        let rounded = (target * factor).round() / factor;
        if reduce_motion || target <= 0. {
            self.target = Some(target);
            self.started = None;
            return rounded;
        }
        if self.target != Some(target) {
            self.target = Some(target);
            self.started = Some(Instant::now());
        }
        let Some(started) = self.started else {
            return rounded;
        };
        let progress = started.elapsed().as_secs_f64() / DURATION.as_secs_f64();
        if progress >= 1. {
            self.started = None;
            return rounded;
        }
        window.request_animation_frame();
        value_at(target, progress, decimals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_runs_from_zero_to_one() {
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
        assert!(ease_out(0.5) > 0.5);
    }

    #[test]
    fn value_is_rounded_and_reaches_the_target() {
        assert_eq!(value_at(12.34, 0., 1), 0.);
        assert_eq!(value_at(12.34, 1., 1), 12.3);
        assert_eq!(value_at(12.34, 2., 1), 12.3);
        let mid = value_at(10., 0.5, 1);
        assert!(mid > 5. && mid < 10.);
    }
}
