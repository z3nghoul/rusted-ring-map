//! Smoothness benchmark: `rusted-ring-map --bench` drives the camera
//! by itself, prints the result and exits. With `--real` it uses the
//! prepared map with spoilers and renewables instead of test markers.

use std::time::{Duration, Instant};

use tracker_core::map::{Camera, MAP_SIZE, MAX_ZOOM};

const WARM_UP: Duration = Duration::from_secs(1);
const PHASE: Duration = Duration::from_secs(5);
const PHASES: [&str; 4] = [
    "flight over the map",
    "zoom in and out",
    "all markers ungrouped",
    "zoom 40-60%",
];

pub struct Bench {
    start: Instant,
    last: Instant,
    /// Frame interval and map draw time, ms.
    frames: [Vec<(f64, f64)>; PHASES.len()],
}

/// Benchmark on real markers.
pub fn real() -> bool {
    std::env::args().any(|arg| arg == "--real")
}

impl Bench {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            frames: Default::default(),
        }
    }

    /// Positions the camera for a frame. Returns `true` if grouping
    /// should be off, and `None` when the benchmark is over.
    pub fn drive(&mut self, camera: &mut Camera) -> Option<bool> {
        let time = self.start.elapsed().saturating_sub(WARM_UP);
        let phase = (time.as_nanos() / PHASE.as_nanos()) as usize;
        let t = time.as_secs_f64() % PHASE.as_secs_f64() / PHASE.as_secs_f64();
        let turn = std::f64::consts::TAU * t;
        let (center, zoom) = match phase {
            0 => ([0.5 + 0.4 * turn.cos(), 0.5 + 0.4 * turn.sin()], 1.0),
            1 => ([0.4, 0.6], 2f64.powf(-1.0 - 4.0 * turn.cos())),
            2 => ([0.5 + 0.05 * turn.sin(), 0.5], 1.0 / 20.0),
            // This is where circles turn into drops and fans form.
            3 => ([0.41, 0.66], 0.5 * 1.25f64.powf((3.0 * turn).sin())),
            _ => return None,
        };
        camera.center = center.map(|c| c * MAP_SIZE);
        // The app doesn't allow closer, and fans for such a zoom aren't prepared.
        camera.zoom = zoom.min(MAX_ZOOM);
        Some(phase == 2)
    }

    pub fn record(&mut self, paint: Duration) {
        let interval = self.last.elapsed();
        self.last = Instant::now();
        if let Some(time) = self.start.elapsed().checked_sub(WARM_UP) {
            let phase = (time.as_nanos() / PHASE.as_nanos()) as usize;
            if let Some(frames) = self.frames.get_mut(phase) {
                frames.push((interval.as_secs_f64() * 1e3, paint.as_secs_f64() * 1e3));
            }
        }
    }

    pub fn report(&self) {
        for (name, frames) in PHASES.iter().zip(&self.frames) {
            let sorted = |value: fn(&(f64, f64)) -> f64| {
                let mut all: Vec<f64> = frames.iter().map(value).collect();
                all.sort_by(f64::total_cmp);
                all
            };
            let (interval, paint) = (sorted(|f| f.0), sorted(|f| f.1));
            let at = |all: &[f64], part: f64| {
                all.get((all.len() as f64 * part) as usize)
                    .copied()
                    .unwrap_or(f64::NAN)
            };
            println!(
                "{name}: {:.0} fps; interval ms: median {:.1}, 99% {:.1}, worst {:.1}; \
                 paint ms: median {:.2}, 99% {:.2}",
                frames.len() as f64 / PHASE.as_secs_f64(),
                at(&interval, 0.5),
                at(&interval, 0.99),
                interval.last().unwrap_or(&f64::NAN),
                at(&paint, 0.5),
                at(&paint, 0.99),
            );
        }
    }
}
