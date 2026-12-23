//! The light effects: seven that follow the music, and ripples that follow your typing.

use crate::analysis::{Analyser, BANDS};
use crate::layout::KEYS;

pub const LEDS: usize = 126;
pub const NAMES: [&str; 9] =
    ["Spectrum", "Mirror", "Beat pulse", "Ripple", "Waterfall", "Fire", "Sparkle", "Typing", "Screen glow"];
/// The one mode that follows your typing instead of the music.
pub const TYPING: usize = 7;
pub const SCREEN: usize = 8;

/// Typing and Screen glow come after all the music modes.
pub fn follows_music(effect: usize) -> bool {
    effect < TYPING
}
const ROWS: usize = 6;

pub type Frame = [[u8; 3]; LEDS];

fn hsv(h: f64, v: f64, s: f64) -> [u8; 3] {
    let (h, v) = (h.rem_euclid(1.0), v.clamp(0.0, 1.0));
    [5.0, 3.0, 1.0].map(|n| {
        let k: f64 = (n + h * 6.0) % 6.0;
        (v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0) as u8
    })
}

/// The colours an effect may use: the full rainbow, or a blend between two colours.
#[derive(Clone, Copy)]
pub struct Palette(pub Option<[[u8; 3]; 2]>);

/// Ready-made themes. The last one uses the two colours picked in the window.
pub const THEMES: [(&str, Palette); 6] = [
    ("Rainbow", Palette(None)),
    ("Ocean", Palette(Some([[0, 50, 255], [0, 255, 180]]))),
    ("Sunset", Palette(Some([[255, 100, 0], [255, 0, 110]]))),
    ("Neon", Palette(Some([[255, 0, 200], [0, 220, 255]]))),
    ("Forest", Palette(Some([[0, 255, 50], [210, 255, 0]]))),
    ("Custom", Palette(None)),
];
pub const CUSTOM: usize = 5;

impl Palette {
    /// The theme's colours laid out from left (0) to right (1).
    pub fn across(self, along: f64, v: f64) -> [u8; 3] {
        // Two-colour themes reach their second colour halfway round the circle.
        self.colour(along * if self.0.is_some() { 0.5 } else { 0.85 }, v, 1.0)
    }

    /// Like `hsv`, but going round the hue circle runs from the first colour to the second and back.
    pub fn colour(self, h: f64, v: f64, s: f64) -> [u8; 3] {
        let Some([a, b]) = self.0 else { return hsv(h, v, s) };
        let mix = 1.0 - (h.rem_euclid(1.0) * 2.0 - 1.0).abs();
        std::array::from_fn(|c| {
            let blend = a[c] as f64 + (b[c] as f64 - a[c] as f64) * mix;
            ((blend + (255.0 - blend) * (1.0 - s)) * v.clamp(0.0, 1.0)) as u8
        })
    }
}

/// Reads a value between bands; `x` runs from 0 (bass) to 1 (treble).
fn at(bands: &[f64; BANDS], x: f64) -> f64 {
    let p = x.clamp(0.0, 1.0) * (BANDS - 1) as f64;
    let i = (p as usize).min(BANDS - 2);
    bands[i] + (bands[i + 1] - bands[i]) * (p - i as f64)
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// xorshift64*: plenty for flicker and sparkles.
struct Random(u64);

impl Random {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.unit()).ln()).sqrt();
        radius * (std::f64::consts::TAU * self.unit()).cos()
    }
}

pub struct Effects {
    time: f64,
    hue: f64,
    rings: Vec<f64>,
    history: [[f64; BANDS]; ROWS],
    tick: f64,
    random: Random,
    flicker: [f64; BANDS],
    glow: [f64; KEYS.len()],
    tint: [f64; KEYS.len()],
    previous: [f64; BANDS],
}

impl Effects {
    pub fn new(seed: u64) -> Self {
        Self {
            time: 0.0,
            hue: 0.0,
            rings: Vec::new(),
            history: [[0.0; BANDS]; ROWS],
            tick: 0.0,
            random: Random(seed | 1),
            flicker: [0.0; BANDS],
            glow: [0.0; KEYS.len()],
            tint: [0.0; KEYS.len()],
            previous: [0.0; BANDS],
        }
    }

    pub fn draw(&mut self, effect: usize, a: &Analyser, beat: bool, dt: f64, palette: Palette) -> Frame {
        let hsv = |h, v, s| palette.colour(h, v, s);
        self.time += dt;
        if beat {
            self.hue += 0.13;
            self.rings.push(0.0);
        }
        self.rings.retain(|r| *r < 1.6);
        self.rings.iter_mut().for_each(|r| *r += dt * 2.6);
        self.tick += dt;
        if self.tick > 0.045 {
            self.tick = 0.0;
            self.history.rotate_right(1);
            self.history[0] = a.level;
        }

        let bass = mean(&a.level[..4]);
        let mut flames = [0.0; BANDS];
        if effect == 5 {
            for b in 0..BANDS {
                self.flicker[b] += (self.random.normal() - self.flicker[b]) * (dt * 12.0).min(1.0);
                flames[b] = (bass * 0.65 + a.level[b] * 0.35) * 6.0 + self.flicker[b] * 1.6 * bass + a.pulse * 1.2;
            }
        }
        if effect == 6 {
            let rise: f64 = (8..BANDS).map(|b| (a.level[b] - self.previous[b]).max(0.0)).sum();
            let chance = (rise * 0.05 + if beat { 0.12 } else { 0.0 }).min(0.5);
            for i in 0..KEYS.len() {
                self.glow[i] *= (-dt / 0.22).exp();
                if self.random.unit() < chance {
                    self.glow[i] = 1.0;
                    self.tint[i] = self.hue + self.random.unit() * 0.24 - 0.12;
                }
            }
        }

        let mut frame = [[0; 3]; LEDS];
        for (i, &(led, x, row)) in KEYS.iter().enumerate() {
            let row = row as f64;
            let edge = (x - 0.5).abs() * 2.0;
            let bar = |pos: f64| at(&a.level, pos) * ROWS as f64 - row;
            frame[led] = match effect {
                0 => hsv(x * 0.8 + self.time * 0.03, bar(x), 1.0),
                // Bass in the middle, treble at both edges.
                1 => hsv(edge * 0.7 + self.hue, bar(edge), 1.0),
                // The whole board hits on the kick.
                2 => {
                    let hit = (a.pulse * 1.5 - edge * 0.5).clamp(0.0, 1.0);
                    hsv(self.hue + edge * 0.15, hit + 0.12 * mean(&a.level), 1.0)
                }
                // A ring leaves the centre on every beat.
                3 => {
                    let d = edge.hypot((row - 2.5) / 5.0 * 0.7);
                    let light = |r: &f64| (-((d - r) / 0.13).powi(2)).exp() * (1.0 - r / 1.6).max(0.0);
                    hsv(self.hue + d * 0.3, self.rings.iter().map(light).sum::<f64>() + 0.15 * bass, 1.0)
                }
                // The newest sound is on the top row and falls down.
                4 => {
                    let band = (x * (BANDS - 1) as f64).round_ties_even() as usize;
                    let v = self.history[ROWS - 1 - row as usize][band];
                    hsv(0.66 - v * 0.66, v.powf(1.5), 1.0)
                }
                // Flames climb with the bass.
                5 => {
                    let v = ((at(&flames, x) - row) / 3.0).clamp(0.0, 1.0);
                    // Real fire colours, or first colour at the edges and second in the heat.
                    let hue = if palette.0.is_some() { v * 0.5 } else { 0.13 * v.powf(1.5) };
                    hsv(hue, v.powf(0.7), 1.0 - 0.35 * v.powi(4))
                }
                // Hi-hats and snares light random keys.
                _ => hsv(self.tint[i], self.glow[i], 1.0 - 0.6 * self.glow[i].powi(6)),
            };
        }
        self.previous = a.level;
        frame
    }
}

/// Rings that spread from pressed keys.
#[derive(Default)]
pub struct Ripples {
    live: Vec<(usize, f64, f64)>, // key, age in seconds, hue
    hue: f64,
}

impl Ripples {
    const LIFE: f64 = 0.6;
    /// Height of one row, measured in board widths.
    const ROW: f64 = 0.064;

    pub fn press(&mut self, key: usize) {
        // Steps by the golden ratio, so neighbouring ripples never share a colour.
        self.hue = (self.hue + 0.618) % 1.0;
        self.live.push((key, 0.0, self.hue));
    }

    pub fn draw(&mut self, frame: &mut Frame, dt: f64, palette: Palette) {
        for &(key, age, hue) in &self.live {
            let (_, x0, row0) = KEYS[key];
            let fade = 1.0 - age / Self::LIFE;
            for (i, &(led, x, row)) in KEYS.iter().enumerate() {
                let d = (x - x0).hypot((row as f64 - row0 as f64) * Self::ROW);
                let ring = (-((d - age * 0.75) / 0.045).powi(2)).exp() * fade;
                let (strength, saturation) = if i == key { (fade, 0.1) } else { (ring, 0.9) };
                let light = palette.colour(hue, 1.0, saturation);
                for c in 0..3 {
                    let base = frame[led][c] as f64;
                    frame[led][c] = (base + (light[c] as f64 - base) * strength) as u8;
                }
            }
        }
        self.live.iter_mut().for_each(|r| r.1 += dt);
        self.live.retain(|r| r.1 < Self::LIFE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::WINDOW;
    use std::f64::consts::TAU;

    fn song() -> Vec<f32> {
        (0..48000 * 3)
            .map(|n| {
                let t = n as f64 / 48000.0;
                let gate = |every: i32, len: i32| if n % every < len { 1.0 } else { 0.0 };
                (0.5 * (TAU * 60.0 * t).sin() * (-((n % 24000) as f64) / 48000.0 / 0.08).exp()
                    + 0.05 * (TAU * 900.0 * t).sin() * gate(12000, 2400)
                    + 0.03 * (TAU * 6000.0 * t).sin() * gate(6000, 960)) as f32
            })
            .collect()
    }

    #[test]
    fn matches_the_python_version() {
        let (song, mut a, mut fx) = (song(), Analyser::new(48000), Effects::new(1));
        let mut golden = include_str!("../tests/golden.txt").lines().peekable();
        let mut compared = 0;
        for i in 0..120 {
            let beat = a.step(&song[i * 960..i * 960 + WINDOW], 0.02);
            let frame = fx.draw(i % 5, &a, beat, 0.02, Palette(None));
            let Some(line) = golden.next_if(|l| l.split(' ').next() == Some(&i.to_string())) else {
                assert!(!beat, "extra beat at step {i}");
                continue;
            };
            let parts: Vec<&str> = line.split(' ').collect();
            assert_eq!(beat, parts[1] == "1", "beat at step {i}");
            for (k, &(led, ..)) in KEYS.iter().enumerate() {
                for c in 0..3 {
                    let at = (k * 3 + c) * 2;
                    let want = u8::from_str_radix(&parts[2][at..at + 2], 16).unwrap();
                    assert!(want.abs_diff(frame[led][c]) <= 2, "step {i} key {k}: {want} vs {}", frame[led][c]);
                }
            }
            compared += 1;
        }
        assert!(compared > 17 && golden.next().is_none());
    }

    #[test]
    fn ripples_spread_then_leave_no_trace() {
        let dark = [[0; 3]; LEDS];
        let key = KEYS.iter().position(|k| k.2 == 2 && k.1 > 0.45).unwrap();
        let changed = |f: &Frame, far: bool| {
            let contrast = |led: usize| (0..3).map(|c| f[led][c] as u32).sum::<u32>();
            KEYS.iter().filter(|k| ((k.1 - KEYS[key].1).abs() > 0.15) == far && contrast(k.0) > 100).count()
        };
        let mut ripples = Ripples::default();
        let draw = |ripples: &mut Ripples| {
            let mut frame = dark;
            ripples.draw(&mut frame, 0.05, Palette(None));
            frame
        };
        assert_eq!(draw(&mut ripples), dark);
        ripples.press(key);
        let first = draw(&mut ripples);
        assert!(first[KEYS[key].0].iter().all(|c| *c > 200) && changed(&first, true) == 0);
        let later: Vec<Frame> = (0..11).map(|_| draw(&mut ripples)).collect();
        assert!(later.iter().any(|f| changed(f, true) > 0), "ring never reached the far keys");
        assert_eq!(draw(&mut ripples), dark);
    }

    #[test]
    fn two_colour_themes_never_leave_their_colours() {
        let [a, b] = [[255, 0, 0], [0, 0, 255]];
        let palette = Palette(Some([a, b]));
        assert_eq!((palette.colour(0.0, 1.0, 1.0), palette.colour(0.5, 1.0, 1.0)), (a, b));
        assert_eq!(palette.colour(0.3, 0.0, 1.0), [0; 3]);
        let song = song();
        // Every music mode except Sparkle and Fire, whose brightest keys turn whitish on purpose.
        for effect in 0..5 {
            let (mut an, mut fx) = (Analyser::new(48000), Effects::new(7));
            for i in 0..120 {
                let beat = an.step(&song[i * 960..i * 960 + WINDOW], 0.02);
                let frame = fx.draw(effect, &an, beat, 0.02, palette);
                assert!(frame.iter().all(|c| c[1] == 0), "{} used green", NAMES[effect]);
            }
        }
    }

    #[test]
    fn every_effect_reacts_then_goes_dark() {
        let song = song();
        for effect in 0..TYPING {
            let (mut a, mut fx) = (Analyser::new(48000), Effects::new(7));
            let mut lit = 0;
            for i in 0..120 {
                let beat = a.step(&song[i * 960..i * 960 + WINDOW], 0.02);
                lit += fx.draw(effect, &a, beat, 0.02, Palette(None)).iter().filter(|c| c.iter().any(|v| *v > 40)).count();
            }
            assert!(lit > 500, "{} barely lit: {lit}", NAMES[effect]);
            let mut last = [[0; 3]; LEDS];
            for _ in 0..150 {
                a.step(&[0.0; WINDOW], 0.02);
                last = fx.draw(effect, &a, false, 0.02, Palette(None));
            }
            assert!(last.iter().flatten().all(|v| *v < 8), "{} stays lit", NAMES[effect]);
        }
    }
}
