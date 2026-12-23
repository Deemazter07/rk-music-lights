//! Things drawn over the current mode: shortcut keys, the volume bar and the timer.

use crate::effects::{Frame, Palette, LEDS};
use crate::layout::{CODES, KEYS};

/// How long the keyboard flashes when the timer ends, in seconds.
pub const FLASH: f64 = 4.0;

/// Decides when the music has stopped for long enough to let typing take over.
#[derive(Default)]
pub struct Quiet {
    pub silence: f64,
    sound: f64,
    on: bool,
}

impl Quiet {
    const AFTER: f64 = 5.0;
    /// Short sounds such as notifications do not count as music.
    const MUSIC: f64 = 1.0;

    pub fn step(&mut self, loud: bool, dt: f64) -> bool {
        if loud {
            self.silence = 0.0;
            self.sound += dt;
        } else {
            self.silence += dt;
            // Gaps between beats are still the same song.
            if self.silence > 0.5 {
                self.sound = 0.0;
            }
        }
        self.on = if self.on { self.sound < Self::MUSIC } else { self.silence > Self::AFTER };
        self.on
    }
}

pub fn set(frame: &mut Frame, code: u8, colour: [u8; 3]) {
    if let Some(i) = CODES.iter().position(|c| *c == code) {
        frame[KEYS[i].0] = colour;
    }
}

/// Fills keys from left to right. The unfilled ones stay faintly lit, to show how far it goes.
fn bar(frame: &mut Frame, palette: Palette, keys: &[u8], filled: f64) {
    for (i, code) in keys.iter().enumerate() {
        let amount = (filled * keys.len() as f64 - i as f64).clamp(0.0, 1.0);
        let along = i as f64 / (keys.len() - 1) as f64;
        set(frame, *code, palette.across(along, 0.08 + 0.92 * amount));
    }
}

/// Key, what Ctrl does with it, and where its colour sits in the theme.
pub const SHORTCUTS: [(u8, &str, f64); 12] = [
    (b'Z', "Undo", 0.0),
    (b'Y', "Redo", 0.0),
    (b'S', "Save", 0.5),
    (b'F', "Find", 0.5),
    (b'N', "New", 0.5),
    (b'T', "Tab", 0.5),
    (b'W', "Close", 0.5),
    (b'P', "Print", 0.5),
    (b'X', "Cut", 1.0),
    (b'C', "Copy", 1.0),
    (b'V', "Paste", 1.0),
    (b'A', "All", 1.0),
];

pub fn shortcuts(palette: Palette) -> Frame {
    let mut frame = [[0; 3]; LEDS];
    for (code, _, along) in SHORTCUTS {
        set(&mut frame, code, palette.across(along, 1.0));
    }
    for ctrl in [0xA2, 0xA3] {
        set(&mut frame, ctrl, [90; 3]);
    }
    frame
}

/// Fills the number row. The rest dims so the bar stands out.
pub fn volume(frame: &mut Frame, palette: Palette, level: f64) {
    frame.iter_mut().flatten().for_each(|c| *c /= 5);
    bar(frame, palette, &row(4), level);
}

/// What the timer can fill.
pub const FILLS: [&str; 4] = ["Top row", "Number row", "All keys, left to right", "All keys, row by row"];

/// The keys of one row, left to right.
pub fn row(number: u8) -> Vec<u8> {
    KEYS.iter().zip(CODES).filter(|(key, _)| key.2 == number).map(|(_, code)| code).collect()
}

/// Fills the whole board. `along` says when a key's turn comes, from 0 to 1.
fn board(frame: &mut Frame, palette: Palette, filled: f64, along: impl Fn(f64, u8) -> f64) {
    const EDGE: f64 = 0.03;
    for (led, x, row) in KEYS {
        let amount = ((filled * (1.0 + EDGE) - along(x, row)) / EDGE).clamp(0.0, 1.0);
        frame[led] = palette.across(x, 0.08 + 0.92 * amount);
    }
}

pub fn timer(frame: &mut Frame, palette: Palette, fill: usize, elapsed: f64, length: f64) {
    if elapsed < length {
        let filled = elapsed / length;
        match fill {
            0 => bar(frame, palette, &row(5), filled),
            1 => bar(frame, palette, &row(4), filled),
            2 => board(frame, palette, filled, |x, _| x),
            // From the bottom row up, like filling a glass.
            _ => board(frame, palette, filled, |x, row| (row as f64 + x) / 6.0),
        }
    } else if elapsed < length + FLASH {
        // One slow pulse a second.
        let v = 0.5 - 0.5 * ((elapsed - length) * std::f64::consts::TAU).cos();
        for (led, x, _) in KEYS {
            frame[led] = palette.across(x, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(frame: &Frame, codes: &[u8]) -> usize {
        let led = |code: &u8| KEYS[CODES.iter().position(|c| c == code).unwrap()].0;
        codes.iter().filter(|c| frame[led(c)].iter().any(|v| *v > 100)).count()
    }

    #[test]
    fn typing_takes_over_only_in_real_silence() {
        let mut quiet = Quiet::default();
        let mut run = |loud: bool, seconds: f64| (0..(seconds * 20.0) as usize).fold(false, |_, _| quiet.step(loud, 0.05));
        assert!(!run(true, 3.0));
        assert!(!run(false, 4.0), "a pause in a song");
        assert!(!run(true, 0.2));
        assert!(run(false, 5.5));
        assert!(run(true, 0.6), "a notification is not music");
        assert!(run(false, 1.0));
        assert!(run(true, 0.8), "two notifications are not music either");
        assert!(!run(true, 0.5));
    }

    #[test]
    fn bars_and_shortcuts_light_the_right_keys() {
        for (level, keys) in [(0.0, 0), (0.2, 3), (1.0, 15)] {
            let mut frame = [[250; 3]; LEDS];
            volume(&mut frame, Palette(None), level);
            assert_eq!(lit(&frame, &CODES), keys);
            assert_eq!(lit(&frame, &row(4)), keys);
        }
        for (elapsed, keys) in [(0.0, 0), (30.0, 8), (59.9, 16), (60.5, 84), (60.0 + FLASH, 0)] {
            let mut frame = [[0; 3]; LEDS];
            timer(&mut frame, Palette(None), 0, elapsed, 60.0);
            assert_eq!(lit(&frame, &CODES), keys, "after {elapsed} s");
        }
        for fill in 0..FILLS.len() {
            let count = |elapsed| {
                let mut frame = [[0; 3]; LEDS];
                timer(&mut frame, Palette(None), fill, elapsed, 60.0);
                lit(&frame, &CODES)
            };
            let all = [16, 15, 84, 84][fill];
            assert_eq!((count(0.0), count(59.99)), (0, all), "{}", FILLS[fill]);
            assert!((all * 2 / 5..=all * 3 / 5).contains(&count(30.0)), "{} at half time", FILLS[fill]);
        }
        assert_eq!(lit(&shortcuts(Palette(None)), &CODES), 12);
    }
}
