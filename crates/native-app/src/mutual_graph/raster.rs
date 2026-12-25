//! Draws thin lines into a picture, off the UI thread: tens of thousands of
//! links are too many to hand to the graphics card each frame.

use std::sync::atomic::{AtomicBool, Ordering};

use super::community::Rgba;

/// A bent line in picture pixels: from `a` to `b`, bent towards `control`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Curve {
    pub a: (f64, f64),
    pub control: (f64, f64),
    pub b: (f64, f64),
    pub width: f64,
}

/// How far a bent line may be off, in pixels.
const FLATNESS: f64 = 0.15;

/// Some rows of a picture: how much of each pixel the lines leave free.
pub(super) struct Rows {
    width: usize,
    top: usize,
    height: usize,
    free: Vec<f32>,
}

impl Rows {
    pub fn new(width: usize, top: usize, height: usize) -> Self {
        Self {
            width,
            top,
            height,
            free: vec![1.; width * height],
        }
    }

    pub fn draw(&mut self, curve: &Curve) {
        let bend = (curve.a.0 - 2. * curve.control.0 + curve.b.0)
            .hypot(curve.a.1 - 2. * curve.control.1 + curve.b.1)
            / 4.;
        let pieces = (bend / FLATNESS).sqrt().ceil().clamp(1., 64.);
        let at = |t: f64| {
            let (first, second, third) = ((1. - t) * (1. - t), 2. * t * (1. - t), t * t);
            (
                first * curve.a.0 + second * curve.control.0 + third * curve.b.0,
                first * curve.a.1 + second * curve.control.1 + third * curve.b.1,
            )
        };
        let mut from = curve.a;
        for piece in 1..=pieces as usize {
            let to = at(piece as f64 / pieces);
            self.line(from, to, curve.width);
            from = to;
        }
    }

    /// Walks the longer direction pixel by pixel. Each line covers, across
    /// it, the two or three pixels it lies on by as much as it overlaps.
    fn line(&mut self, a: (f64, f64), b: (f64, f64), width: f64) {
        let top = self.top as f64;
        let (a, b) = ((a.0, a.1 - top), (b.0, b.1 - top));
        let flat = (b.0 - a.0).abs() >= (b.1 - a.1).abs();
        let turn = |p: (f64, f64)| if flat { p } else { (p.1, p.0) };
        let (mut a, mut b) = (turn(a), turn(b));
        if a.0 > b.0 {
            std::mem::swap(&mut a, &mut b);
        }
        let along = b.0 - a.0;
        if along < f64::EPSILON {
            return;
        }
        let (length, breadth, step, stride) = if flat {
            (self.width, self.height, 1, self.width)
        } else {
            (self.height, self.width, self.width, 1)
        };
        let slope = (b.1 - a.1) / along;
        let half = width / 2. * slope.hypot(1.);
        // The pixels whose middle the line passes: two lines that meet share
        // none.
        let first = (a.0 - 0.5).ceil().max(0.) as usize;
        let last = (b.0 - 0.5).ceil().clamp(0., length as f64) as usize;
        for u in first..last {
            let middle = a.1 + (u as f64 + 0.5 - a.0) * slope;
            let (low, high) = (middle - half, middle + half);
            let from = low.floor().max(0.) as usize;
            let to = high.ceil().clamp(0., breadth as f64) as usize;
            for v in from..to {
                let covered = high.min(v as f64 + 1.) - low.max(v as f64);
                self.free[u * step + v * stride] *= 1. - covered.clamp(0., 1.) as f32;
            }
        }
    }
}

/// The rows as opaque BGRA pixels: `below` over `background`, `above` on top.
pub(super) fn blend(background: Rgba, below: (&Rows, Rgba), above: (&Rows, Rgba)) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(below.0.free.len() * 4);
    for (low, high) in below.0.free.iter().zip(&above.0.free) {
        let channel = |i: usize| {
            let under = below.1[i] + (background[i] - below.1[i]) * low;
            (above.1[i] + (under - above.1[i]) * high).round() as u8
        };
        bytes.extend([channel(2), channel(1), channel(0), 255]);
    }
    bytes
}

/// Runs `draw` for bands of `height` rows on a few threads and joins what
/// they return. `None` once `stop` is set.
pub(super) fn in_bands(
    height: usize,
    stop: &AtomicBool,
    draw: impl Fn(usize, usize) -> Vec<u8> + Sync,
) -> Option<Vec<u8>> {
    // Half the processor at most: a game may be running.
    let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let rows = height.div_ceil(threads).max(1);
    let bands: Vec<Vec<u8>> = std::thread::scope(|scope| {
        let draw = &draw;
        let bands: Vec<_> = (0..height)
            .step_by(rows)
            .map(|top| scope.spawn(move || draw(top, rows.min(height - top))))
            .collect();
        bands
            .into_iter()
            .map(|band| band.join().unwrap_or_default())
            .collect()
    });
    (!stop.load(Ordering::Relaxed)).then(|| bands.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn straight(a: (f64, f64), b: (f64, f64), width: f64) -> Curve {
        Curve {
            a,
            b,
            control: ((a.0 + b.0) / 2., (a.1 + b.1) / 2.),
            width,
        }
    }

    fn covered(rows: &Rows) -> f64 {
        rows.free.iter().map(|free| f64::from(1. - free)).sum()
    }

    #[test]
    fn a_line_covers_its_length_times_its_width() {
        for (a, b) in [
            ((10., 50.), (90., 50.)),
            ((50., 10.), (50., 90.)),
            ((10., 20.), (90., 70.)),
            ((80., 90.), (30., 10.)),
        ] {
            let mut rows = Rows::new(100, 0, 100);
            rows.draw(&straight(a, b, 0.5));
            let area = (b.0 - a.0).hypot(b.1 - a.1) * 0.5;
            assert!((covered(&rows) - area).abs() < area * 0.03);
        }
    }

    #[test]
    fn a_line_past_the_picture_is_cut_off() {
        let mut rows = Rows::new(20, 0, 20);
        rows.draw(&straight((-50., -40.), (80., 90.), 1.));
        rows.draw(&straight((-50., 200.), (80., 300.), 1.));
        assert!(covered(&rows) > 0. && covered(&rows) < 40.);
    }

    #[test]
    fn bands_draw_what_the_whole_would() {
        let curve = Curve {
            a: (3., 4.),
            control: (70., 10.),
            b: (55., 58.),
            width: 0.7,
        };
        let mut whole = Rows::new(64, 0, 64);
        whole.draw(&curve);
        let mut parts = Vec::new();
        for top in [0, 20, 40] {
            let mut rows = Rows::new(64, top, 20.min(64 - top));
            rows.draw(&curve);
            parts.extend(rows.free);
        }
        let mut last = Rows::new(64, 60, 4);
        last.draw(&curve);
        parts.extend(last.free);
        for (a, b) in whole.free.iter().zip(&parts) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn pixels_mix_both_kinds_over_the_background() {
        let (mut below, mut above) = (Rows::new(1, 0, 1), Rows::new(1, 0, 1));
        (below.free[0], above.free[0]) = (0.5, 1.);
        let (black, white, red) = ([0., 0., 0., 1.], [255., 255., 255., 1.], [255., 0., 0., 1.]);
        assert_eq!(
            blend(black, (&below, white), (&above, red)),
            [128, 128, 128, 255]
        );
        above.free[0] = 0.;
        assert_eq!(
            blend(black, (&below, white), (&above, red)),
            [0, 0, 255, 255]
        );
    }
}
