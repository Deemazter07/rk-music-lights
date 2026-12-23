//! Turns the newest slice of sound into 16 band levels and a beat flag.

use std::f64::consts::PI;

pub const WINDOW: usize = 2048;
pub const BANDS: usize = 16;

pub struct Analyser {
    window: Vec<f64>,
    twiddle: Vec<(f64, f64)>,
    bins: Vec<Vec<usize>>,
    low: Vec<usize>,
    reference: [f64; BANDS],
    average: f64,
    peak: f64,
    since_beat: f64,
    pub level: [f64; BANDS],
    pub pulse: f64,
}

impl Analyser {
    pub fn new(rate: u32) -> Self {
        let hann = |n: usize, len: usize| 0.5 - 0.5 * (2.0 * PI * n as f64 / (len - 1) as f64).cos();
        // Lopsided window: the weight sits about 5 ms from "now" instead of mid-buffer.
        let window = (0..1792).map(|n| hann(n, 3584)).chain((256..512).map(|n| hann(n, 512))).collect();
        let freq = |bin: usize| bin as f64 * rate as f64 / WINDOW as f64;
        let edge = |i: usize| 40.0 * (14000.0f64 / 40.0).powf(i as f64 / BANDS as f64);
        let all = 0..=WINDOW / 2;
        let bins = (0..BANDS)
            .map(|b| {
                let inside: Vec<usize> =
                    all.clone().filter(|&i| freq(i) >= edge(b) && freq(i) < edge(b + 1)).collect();
                if !inside.is_empty() {
                    return inside;
                }
                let centre = (edge(b) * edge(b + 1)).sqrt();
                let distance = |i: &usize| (freq(*i) - centre).abs();
                vec![all.clone().min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap()]
            })
            .collect();
        Self {
            window,
            twiddle: (0..WINDOW / 2)
                .map(|k| (-2.0 * PI * k as f64 / WINDOW as f64).sin_cos())
                .map(|(sin, cos)| (cos, sin))
                .collect(),
            bins,
            low: all.filter(|&i| (35.0..=150.0).contains(&freq(i))).collect(),
            reference: [1e-3; BANDS],
            average: 0.0,
            peak: 1e-3,
            since_beat: 9.0,
            level: [0.0; BANDS],
            pulse: 0.0,
        }
    }

    /// Squared magnitude per FFT bin of `WINDOW` samples (in-place radix-2).
    fn spectrum(&self, samples: &[f32]) -> Vec<f64> {
        let mut a = vec![(0.0, 0.0); WINDOW];
        let shift = usize::BITS - WINDOW.trailing_zeros();
        for (i, (&s, w)) in samples.iter().zip(&self.window).enumerate() {
            a[i.reverse_bits() >> shift] = (s as f64 * w, 0.0);
        }
        let mut half = 1;
        while half < WINDOW {
            for start in (0..WINDOW).step_by(half * 2) {
                for k in 0..half {
                    let (c, s) = self.twiddle[k * (WINDOW / 2 / half)];
                    let (re, im) = a[start + k + half];
                    let t = (re * c - im * s, re * s + im * c);
                    let u = a[start + k];
                    a[start + k] = (u.0 + t.0, u.1 + t.1);
                    a[start + k + half] = (u.0 - t.0, u.1 - t.1);
                }
            }
            half *= 2;
        }
        a[..=WINDOW / 2].iter().map(|(re, im)| (re * re + im * im) / (512.0 * 512.0)).collect()
    }

    /// Returns true when a beat starts. `samples` must hold exactly `WINDOW` values.
    pub fn step(&mut self, samples: &[f32], dt: f64) -> bool {
        assert_eq!(samples.len(), WINDOW);
        let power = self.spectrum(samples);
        let size = |bins: &[usize]| bins.iter().map(|&i| power[i]).sum::<f64>().sqrt();
        let mag: Vec<f64> = self.bins.iter().map(|b| size(b)).collect();
        let floor = (mag.iter().cloned().fold(0.0, f64::max) * 0.05).max(1e-3);
        for b in 0..BANDS {
            // Auto gain: each band is judged against its own recent loudness.
            self.reference[b] = mag[b].max(self.reference[b] * (-dt / 8.0).exp()).max(floor);
            let now = if mag[b] < 2e-4 { 0.0 } else { (mag[b] / self.reference[b]).clamp(0.0, 1.0).powf(0.8) };
            self.level[b] = now.max(self.level[b] * (-dt / 0.09).exp());
        }
        let bass = size(&self.low);
        self.peak = bass.max(self.peak * (-dt / 6.0).exp()).max(1e-3);
        self.since_beat += dt;
        let beat = bass > 1.4 * self.average && bass > 0.3 * self.peak && self.since_beat > 0.2;
        self.average += (bass - self.average) * (1.0 - (-dt / 0.4).exp());
        self.pulse = if beat { 1.0 } else { self.pulse * (-dt / 0.14).exp() };
        if beat {
            self.since_beat = 0.0;
        }
        beat
    }
}
