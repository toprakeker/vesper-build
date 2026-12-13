/// Damped spring with mass 1, the model Compose's `spring()` uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub stiffness: f64,
    pub damping_ratio: f64,
}

/// Settled = within this fraction of the target and staying there.
const SETTLE_BAND: f64 = 0.005;

impl Spring {
    /// Position at `t` seconds for a move from 0 to 1, starting at rest.
    pub fn position(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        let w = self.stiffness.sqrt();
        let z = self.damping_ratio;
        if (z - 1.0).abs() < 1e-9 {
            1.0 - (-w * t).exp() * (1.0 + w * t)
        } else if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            1.0 - (-z * w * t).exp() * ((wd * t).cos() + z / (1.0 - z * z).sqrt() * (wd * t).sin())
        } else {
            let s = (z * z - 1.0).sqrt();
            let r1 = -w * (z - s);
            let r2 = -w * (z + s);
            // x(0)=0, x'(0)=0
            let c2 = r1 / (r2 - r1);
            let c1 = -1.0 - c2;
            1.0 + c1 * (r1 * t).exp() + c2 * (r2 * t).exp()
        }
    }

    /// Peak overshoot as a fraction of the distance (0 for damping ratio >= 1).
    pub fn overshoot(&self) -> f64 {
        let z = self.damping_ratio;
        if z >= 1.0 {
            0.0
        } else {
            (-z * std::f64::consts::PI / (1.0 - z * z).sqrt()).exp()
        }
    }

    /// Time until the spring stays within 0.5 % of the target, in ms (scan at 1 ms, max 5 s).
    pub fn settle_ms(&self) -> u32 {
        let mut last_out = 0u32;
        for ms in 0..=5000u32 {
            if (1.0 - self.position(ms as f64 / 1000.0)).abs() > SETTLE_BAND {
                last_out = ms;
            }
        }
        (last_out + 1).min(5000)
    }

    /// Cubic-bezier control points (x1, y1, x2, y2) that approximate the spring curve over
    /// `settle_ms()`. Coarse grid, then a finer grid around the best hit.
    pub fn fit_bezier(&self) -> [f64; 4] {
        let total = self.settle_ms() as f64 / 1000.0;
        let samples: Vec<f64> = (0..=48).map(|i| i as f64 / 48.0).collect();
        let err = |p: [f64; 4]| -> f64 {
            samples
                .iter()
                .map(|&u| {
                    let (x, y) = cubic(p, u);
                    let d = y - self.position(x * total);
                    d * d
                })
                .sum::<f64>()
        };
        let mut best = ([0.2, 0.0, 0.0, 1.0], f64::MAX);
        let grid = |lo: f64, hi: f64, step: f64| {
            let n = ((hi - lo) / step).round() as i32;
            (0..=n).map(move |i| lo + i as f64 * step)
        };
        for x1 in grid(0.0, 0.6, 0.1) {
            for y1 in grid(0.0, 2.0, 0.1) {
                for x2 in grid(0.0, 1.0, 0.1) {
                    for y2 in grid(0.8, 1.6, 0.1) {
                        let e = err([x1, y1, x2, y2]);
                        if e < best.1 {
                            best = ([x1, y1, x2, y2], e);
                        }
                    }
                }
            }
        }
        let c = best.0;
        for x1 in grid((c[0] - 0.1).max(0.0), (c[0] + 0.1).min(1.0), 0.02) {
            for y1 in grid(c[1] - 0.1, c[1] + 0.1, 0.02) {
                for x2 in grid((c[2] - 0.1).max(0.0), (c[2] + 0.1).min(1.0), 0.02) {
                    for y2 in grid(c[3] - 0.1, c[3] + 0.1, 0.02) {
                        let e = err([x1, y1, x2, y2]);
                        if e < best.1 {
                            best = ([x1, y1, x2, y2], e);
                        }
                    }
                }
            }
        }
        best.0.map(|v| (v * 100.0).round() / 100.0)
    }
}

fn cubic(p: [f64; 4], u: f64) -> (f64, f64) {
    let a = 3.0 * (1.0 - u) * (1.0 - u) * u;
    let b = 3.0 * (1.0 - u) * u * u;
    let c = u * u * u;
    (a * p[0] + b * p[2] + c, a * p[1] + b * p[3] + c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_reaches_target() {
        for z in [0.55, 0.7, 1.0, 1.4] {
            let s = Spring { stiffness: 400.0, damping_ratio: z };
            assert!((s.position(3.0) - 1.0).abs() < 1e-3, "z={z}");
            assert_eq!(s.position(0.0), 0.0);
        }
    }

    #[test]
    fn overshoot_matches_simulation() {
        let s = Spring { stiffness: 400.0, damping_ratio: 0.55 };
        let peak = (0..2000).map(|ms| s.position(ms as f64 / 1000.0)).fold(0.0, f64::max);
        assert!((peak - 1.0 - s.overshoot()).abs() < 0.005, "peak {peak}");
    }

    #[test]
    fn stiffer_settles_faster() {
        let soft = Spring { stiffness: 200.0, damping_ratio: 0.9 };
        let hard = Spring { stiffness: 1500.0, damping_ratio: 0.7 };
        assert!(hard.settle_ms() < soft.settle_ms());
        assert!(hard.settle_ms() > 50 && soft.settle_ms() < 1000);
    }

    #[test]
    fn bezier_fit_is_close() {
        for s in [
            Spring { stiffness: 1500.0, damping_ratio: 0.7 },
            Spring { stiffness: 400.0, damping_ratio: 0.55 },
            Spring { stiffness: 200.0, damping_ratio: 0.9 },
        ] {
            let p = s.fit_bezier();
            let total = s.settle_ms() as f64 / 1000.0;
            let errs: Vec<f64> = (0..=100)
                .map(|i| {
                    let (x, y) = cubic(p, i as f64 / 100.0);
                    (y - s.position(x * total)).abs()
                })
                .collect();
            let worst = errs.iter().copied().fold(0.0, f64::max);
            let rms = (errs.iter().map(|e| e * e).sum::<f64>() / errs.len() as f64).sqrt();
            // One bezier has a single overshoot; bouncier springs ring a little more than that,
            // so they get a looser bound. Exact springs are for Rust-driven animation.
            let bound = if s.overshoot() > 0.1 { 0.1 } else { 0.06 };
            assert!(worst < bound && rms < 0.03, "{s:?} -> {p:?} worst {worst} rms {rms}");
            assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[2]));
        }
    }
}
