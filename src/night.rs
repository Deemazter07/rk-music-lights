//! Overall brightness, and dimming at night.

use crate::effects::Frame;

/// Percent. Below 10 most colours round down to nothing.
pub const BRIGHTNESS: std::ops::RangeInclusive<u32> = 10..=100;
/// What night mode can dim to, in percent.
pub const LEVELS: [u32; 6] = [0, 10, 20, 30, 40, 50];

/// `from` and `to` are whole hours, and the night usually runs past midnight.
pub fn is_night(hour: u32, from: u32, to: u32) -> bool {
    if from <= to {
        (from..to).contains(&hour)
    } else {
        hour >= from || hour < to
    }
}

/// Moves towards the wanted level, taking a second from dark to full, so it never jumps.
pub fn fade(level: f64, wanted: f64, dt: f64) -> f64 {
    level + (wanted - level).clamp(-dt, dt)
}

pub fn dim(mut frame: Frame, level: f64) -> Frame {
    frame.iter_mut().flatten().for_each(|c| *c = (*c as f64 * level).round() as u8);
    frame
}

#[test]
fn nights_pass_midnight_and_fades_arrive() {
    let nights = |from, to| (0..24).filter(|h| is_night(*h, from, to)).collect::<Vec<_>>();
    assert_eq!(nights(22, 2), [0, 1, 22, 23]);
    assert_eq!(nights(1, 4), [1, 2, 3]);
    assert!(nights(5, 5).is_empty());
    let mut level = 1.0;
    for _ in 0..19 {
        level = fade(level, 0.3, 0.05);
    }
    assert_eq!(level, 0.3);
    let frame = dim([[255, 100, 0]; crate::effects::LEDS], level);
    assert_eq!((frame[0], dim(frame, 1.0) == frame), ([77, 30, 0], true));
}
