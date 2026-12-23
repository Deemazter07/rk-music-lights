//! Shows when Claude Code is working, needs an answer, or has finished.
//!
//! Claude Code runs `rk-music-lights.exe --claude EVENT` through its hooks. That short-lived copy
//! passes the event on to the running app as a window message.

use crate::effects::Frame;
use crate::extras::{row, set};
use crate::layout::KEYS;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::time::{Duration, Instant};

/// The words used in Claude's settings. Their positions are sent to the running app.
pub const EVENTS: [&str; 4] = ["working", "waiting", "done", "stopped"];
const WORKING: usize = 0;
const WAITING: usize = 1;
const DONE: usize = 2;

const ORANGE: [f64; 3] = [255.0, 125.0, 0.0];
const YELLOW: [f64; 3] = [255.0, 200.0, 0.0];
const GREEN: [f64; 3] = [0.0, 255.0, 60.0];

/// Quick answers do not flash the whole keyboard, since you are probably still looking.
const LONG: Duration = Duration::from_secs(10);
const FLASH: Duration = Duration::from_secs(3);
/// Claude may have been closed without saying so.
const FORGET: Duration = Duration::from_secs(60 * 60);

struct Session {
    id: u64,
    waiting: bool,
    started: Instant,
    heard: Instant,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Show {
    Nothing,
    Working,
    Waiting,
    Flash(Duration),
    Finished,
}

pub struct Claude {
    sessions: Vec<Session>,
    /// When the last one finished, and whether it had been working for long.
    finished: Option<(Instant, bool)>,
}

impl Claude {
    pub const fn new() -> Self {
        Self { sessions: Vec::new(), finished: None }
    }

    pub fn hear(&mut self, event: usize, id: u64, now: Instant) {
        let known = self.sessions.iter().position(|s| s.id == id);
        if event == WORKING || event == WAITING {
            let at = known.unwrap_or_else(|| {
                self.sessions.push(Session { id, waiting: false, started: now, heard: now });
                self.sessions.len() - 1
            });
            self.sessions[at].waiting = event == WAITING;
            self.sessions[at].heard = now;
            return;
        }
        let session = known.map(|at| self.sessions.remove(at));
        if event == DONE {
            self.finished = Some((now, session.is_some_and(|s| now - s.started >= LONG)));
        }
    }

    /// `idle` is how long the mouse and keyboard have not been touched.
    pub fn show(&mut self, now: Instant, idle: Duration) -> Show {
        self.sessions.retain(|s| now - s.heard < FORGET);
        if let Some((at, long)) = self.finished {
            let since = now - at;
            if long && since < FLASH {
                return Show::Flash(since);
            }
            // You are back, so you have seen it.
            if since >= FLASH && idle < since - FLASH {
                self.finished = None;
            }
        }
        if self.sessions.iter().any(|s| s.waiting) {
            Show::Waiting
        } else if !self.sessions.is_empty() {
            Show::Working
        } else if self.finished.is_some() {
            Show::Finished
        } else {
            Show::Nothing
        }
    }
}

/// `seconds` is any steady clock. `number` is the row to use.
pub fn draw(frame: &mut Frame, show: Show, seconds: f64, number: u8) {
    let light = |colour: [f64; 3], v: f64| colour.map(|c| (c * v) as u8);
    let pulse = |t: f64| 0.5 - 0.5 * (t * std::f64::consts::TAU).cos();
    if let Show::Flash(since) = show {
        for (led, _, _) in KEYS {
            frame[led] = light(GREEN, pulse(since.as_secs_f64()));
        }
        return;
    }
    let keys = row(number);
    let last = (keys.len() - 1) as f64;
    // There and back every 2.4 seconds.
    let head = last * pulse(seconds / 2.4);
    for (i, code) in keys.into_iter().enumerate() {
        let colour = match show {
            Show::Working => light(ORANGE, (1.0 - (i as f64 - head).abs() / 3.5).max(0.06)),
            Show::Waiting => light(YELLOW, 0.15 + 0.85 * pulse(seconds)),
            Show::Finished => light(GREEN, 0.6),
            Show::Nothing | Show::Flash(_) => return,
        };
        set(frame, code, colour);
    }
}

/// Tells Claude conversations apart. Nothing else in the text is looked at.
fn session(input: &str) -> u64 {
    let id = input.split_once("\"session_id\":").and_then(|(_, rest)| rest.split('"').nth(1));
    let mut hasher = DefaultHasher::new();
    id.unwrap_or_default().hash(&mut hasher);
    hasher.finish()
}

/// Which event Claude is reporting, and from which conversation.
pub fn report(word: Option<&String>) -> Option<(usize, u64)> {
    let event = EVENTS.iter().position(|e| word.is_some_and(|w| w == e))?;
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).ok()?;
    Some((event, session(&String::from_utf8_lossy(&input))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_two_conversations() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let (away, here) = (Duration::from_secs(999), Duration::ZERO);
        let mut c = Claude::new();
        assert_eq!(c.show(at(0), here), Show::Nothing);
        c.hear(0, 1, at(0));
        c.hear(0, 2, at(5));
        c.hear(1, 1, at(6));
        assert_eq!(c.show(at(7), here), Show::Waiting);
        c.hear(0, 1, at(8));
        assert_eq!(c.show(at(9), here), Show::Working);
        c.hear(2, 1, at(20));
        assert_eq!(c.show(at(21), here), Show::Flash(Duration::from_secs(1)));
        assert_eq!(c.show(at(24), away), Show::Working, "the other one is still going");
        c.hear(2, 2, at(30));
        assert_eq!(c.show(at(40), away), Show::Finished, "stays until you are back");
        assert_eq!(c.show(at(41), here), Show::Nothing);
        c.hear(0, 1, at(50));
        c.hear(2, 1, at(52));
        assert_eq!(c.show(at(52), here), Show::Finished, "a quick answer does not flash");
        assert_eq!(c.show(at(60), here), Show::Nothing);
        c.hear(0, 1, at(70));
        c.hear(3, 1, at(90));
        assert_eq!(c.show(at(91), here), Show::Nothing, "stopping it is not finishing");
        c.hear(0, 1, at(100));
        assert_eq!(c.show(at(100 + 3601), here), Show::Nothing, "forgotten");
    }

    #[test]
    fn tells_conversations_apart() {
        let a = session(r#"{"session_id":"abc","prompt":"say \"session_id\":\"x\""}"#);
        assert_eq!(a, session(r#"{"prompt":"\"session_id\":\"x\"", "session_id": "abc"}"#));
        assert_ne!(a, session(r#"{"session_id":"abd"}"#));
    }
}
