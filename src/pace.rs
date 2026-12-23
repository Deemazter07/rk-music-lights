//! Decides when the keyboard may be sent a frame.
//!
//! Typing and lights share one small chip. Sending without a break sometimes lost key presses, or delayed a
//! key's release so that Windows repeated the letter. So typing comes first, and unchanged frames are skipped.

use crate::effects::Frame;
use crate::layout::CODES;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

/// No frames for this long after any key goes down or up. Raise it if typing still suffers.
const TYPING: Duration = Duration::from_millis(400);
/// Between frames while a key stays down, as in games, so its release is rarely held up.
const HELD: Duration = Duration::from_millis(250);
/// An unchanged frame is sent again this often, which also notices an unplugged keyboard.
const REFRESH: Duration = Duration::from_secs(1);

pub type Held = [bool; CODES.len()];

/// Which keys are down now. Only compared with the previous answer, never stored or sent.
pub fn held() -> Held {
    CODES.map(|code| unsafe { GetAsyncKeyState(code as i32) } < 0)
}

pub struct Pace {
    held: Held,
    touched: Option<Instant>,
    sent: Option<(Instant, Frame)>,
}

impl Pace {
    pub const fn new() -> Self {
        Self { held: [false; CODES.len()], touched: None, sent: None }
    }

    /// Whether to send this frame now. If so, it counts as sent.
    pub fn send(&mut self, frame: &Frame, held: Held, now: Instant) -> bool {
        if held != self.held {
            (self.held, self.touched) = (held, Some(now));
        }
        if self.touched.is_some_and(|t| now.duration_since(t) < TYPING) {
            return false;
        }
        if let Some((at, last)) = &self.sent {
            let age = now.duration_since(*at);
            if age < REFRESH && (last == frame || (held.contains(&true) && age < HELD)) {
                return false;
            }
        }
        self.sent = Some((now, *frame));
        true
    }
}

#[test]
fn typing_comes_first() {
    use crate::effects::LEDS;
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let (up, mut down) = ([false; CODES.len()], [false; CODES.len()]);
    down[20] = true;
    let (a, b) = ([[0; 3]; LEDS], [[9; 3]; LEDS]);
    let mut pace = Pace::new();
    assert!(pace.send(&a, up, at(0)));
    assert!(!pace.send(&a, up, at(50)), "unchanged");
    assert!(pace.send(&b, up, at(100)), "changed");
    assert!(pace.send(&b, up, at(1100)), "refreshed");
    assert!(!pace.send(&a, down, at(1200)), "key down");
    assert!(!pace.send(&a, up, at(1500)), "key up");
    assert!(!pace.send(&a, up, at(1850)), "just typed");
    assert!(pace.send(&a, up, at(1900)), "typing over");
    assert!(!pace.send(&b, down, at(2000)));
    assert!(pace.send(&b, down, at(2400)), "held");
    assert!(!pace.send(&a, down, at(2500)), "held, too soon");
    assert!(pace.send(&a, down, at(2650)), "held, slower");
}
