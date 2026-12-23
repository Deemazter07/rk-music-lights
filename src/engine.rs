//! The background loop: sound in, light frames out. The tray only talks to it through `Shared`.

use crate::alerts::{self, Alerts};
use crate::analysis::{Analyser, WINDOW};
use crate::audio::Loopback;
use crate::claude::{self, Claude, Show};
use crate::effects::{Effects, Frame, follows_music, Palette, Ripples, CUSTOM, LEDS, SCREEN, THEMES, TYPING};
use crate::extras::{self, Quiet};
use crate::keyboard::Keyboard;
use crate::night;
use crate::pace::{self, Pace};
use crate::screen::Screen;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_CONTROL, VK_MENU};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

pub const MAX_DELAY: u32 = 800;
/// About as long as sending a frame takes, so skipped frames keep the same rhythm.
const SKIPPED: Duration = Duration::from_millis(45);

pub const STARTING: u32 = 0;
pub const RUNNING: u32 = 1;
pub const NO_KEYBOARD: u32 = 2;
pub const NO_SOUND: u32 = 3;
pub const PAUSED: u32 = 4;

pub struct Shared {
    pub effect: AtomicUsize,
    pub delay_ms: AtomicU32,
    pub theme: AtomicUsize,
    /// The two colours of the Custom theme, as 0xRRGGBB.
    pub custom: [AtomicU32; 2],
    pub paused: AtomicBool,
    pub quit: AtomicBool,
    /// Nothing has been playing for a while.
    pub silent: AtomicBool,
    /// Windows is not giving out the screen picture, for example while the PC is locked.
    pub no_screen: AtomicBool,
    /// Let typing take over when the music stops.
    pub quiet_ripples: AtomicBool,
    pub shortcuts: AtomicBool,
    pub volume_bar: AtomicBool,
    /// Show what Claude Code is doing.
    pub claude_lights: AtomicBool,
    pub claude: Mutex<Claude>,
    pub alerts: Mutex<Alerts>,
    /// Ripples are being drawn, by choice or because it is quiet.
    pub rippling: AtomicBool,
    /// Percent.
    pub brightness: AtomicU32,
    pub night: AtomicBool,
    /// The hours it starts and ends.
    pub night_hours: [AtomicU32; 2],
    /// Percent.
    pub night_level: AtomicU32,
    pub timer_minutes: AtomicU32,
    /// Which of `extras::FILLS` the timer uses.
    pub timer_fill: AtomicUsize,
    /// Ctrl is held and the shortcut keys are lit.
    pub showing_shortcuts: AtomicBool,
    /// When the timer started and how long it runs.
    pub timer: Mutex<Option<(Instant, Duration)>>,
    /// Keys pressed since the last frame, as positions in `KEYS`.
    pub presses: Mutex<Vec<usize>>,
    pub state: AtomicU32,
    pub fps: AtomicU32,
    pub frames: AtomicU32,
    pub beats: AtomicU32,
    pub freezes: AtomicU32,
    /// The latest colours, for the preview in the window.
    pub frame: Mutex<Frame>,
}

impl Shared {
    pub const fn new() -> Self {
        Self {
            effect: AtomicUsize::new(0),
            delay_ms: AtomicU32::new(0),
            theme: AtomicUsize::new(0),
            custom: [AtomicU32::new(0), AtomicU32::new(0)],
            paused: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            no_screen: AtomicBool::new(false),
            quiet_ripples: AtomicBool::new(false),
            shortcuts: AtomicBool::new(false),
            volume_bar: AtomicBool::new(false),
            claude_lights: AtomicBool::new(false),
            claude: Mutex::new(Claude::new()),
            alerts: Mutex::new(Alerts::new()),
            rippling: AtomicBool::new(false),
            brightness: AtomicU32::new(100),
            night: AtomicBool::new(false),
            night_hours: [AtomicU32::new(22), AtomicU32::new(7)],
            night_level: AtomicU32::new(30),
            timer_minutes: AtomicU32::new(25),
            timer_fill: AtomicUsize::new(0),
            showing_shortcuts: AtomicBool::new(false),
            timer: Mutex::new(None),
            presses: Mutex::new(Vec::new()),
            state: AtomicU32::new(STARTING),
            fps: AtomicU32::new(0),
            frames: AtomicU32::new(0),
            beats: AtomicU32::new(0),
            freezes: AtomicU32::new(0),
            frame: Mutex::new([[0; 3]; LEDS]),
        }
    }

    pub fn custom_colour(&self, which: usize) -> [u8; 3] {
        let [_, r, g, b] = self.custom[which].load(Relaxed).to_be_bytes();
        [r, g, b]
    }

    pub fn palette(&self, theme: usize) -> Palette {
        match theme {
            CUSTOM => Palette(Some([self.custom_colour(0), self.custom_colour(1)])),
            _ => THEMES[theme].1,
        }
    }

    /// Night mode is on and it is one of its hours.
    pub fn is_night(&self) -> bool {
        let [from, to] = [0, 1].map(|i: usize| self.night_hours[i].load(Relaxed));
        self.night.load(Relaxed) && night::is_night(unsafe { GetLocalTime() }.wHour as u32, from, to)
    }

    /// How bright the keyboard should be now, in percent. Night mode never makes it brighter.
    pub fn level(&self) -> u32 {
        let usual = self.brightness.load(Relaxed);
        if self.is_night() { usual.min(self.night_level.load(Relaxed)) } else { usual }
    }

    fn stopping(&self) -> bool {
        self.quit.load(Relaxed) || self.paused.load(Relaxed)
    }

    /// Time since the timer started, and its length.
    fn timer(&self) -> Option<(Duration, Duration)> {
        let timer = *self.timer.lock().unwrap_or_else(|e| e.into_inner());
        timer.map(|(start, length)| (start.elapsed(), length))
    }

    pub fn timer_left(&self) -> Option<Duration> {
        self.timer().and_then(|(elapsed, length)| length.checked_sub(elapsed)).filter(|left| !left.is_zero())
    }

    /// Only kept while ripples are being drawn, so presses never pile up.
    pub fn press(&self, key: usize) {
        if self.state.load(Relaxed) == RUNNING && self.rippling.load(Relaxed) {
            let mut presses = self.presses.lock().unwrap_or_else(|e| e.into_inner());
            if presses.len() < 32 {
                presses.push(key);
            }
        }
    }

    pub fn alerts(&self) -> MutexGuard<'_, Alerts> {
        self.alerts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn show(&self, frame: Frame) {
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) = frame;
    }

    /// Reports a problem and waits a moment before the next try.
    fn retry_later(&self, state: u32) {
        self.state.store(state, Relaxed);
        for _ in 0..20 {
            if self.quit.load(Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// How long the mouse and keyboard have not been touched.
fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let known = unsafe { GetLastInputInfo(&mut last) }.as_bool();
    let ms = unsafe { GetTickCount() }.wrapping_sub(last.dwTime);
    Duration::from_millis(if known { ms as u64 } else { 0 })
}

pub fn run(shared: &Shared) {
    // S_FALSE only means COM was already initialised on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // At normal priority the 2 ms pause between packets sometimes took 35 ms, dropping to 7 fps.
    // This thread sleeps almost all the time, so it does not hold up other apps.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    while !shared.quit.load(Relaxed) {
        if shared.paused.load(Relaxed) {
            shared.state.store(PAUSED, Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let Some(mut keyboard) = Keyboard::open() else {
            shared.retry_later(NO_KEYBOARD);
            continue;
        };
        let Ok(mut sound) = Loopback::open() else {
            shared.retry_later(NO_SOUND);
            continue;
        };
        play(shared, &mut keyboard, &mut sound);
        shared.show([[0; 3]; LEDS]);
        shared.showing_shortcuts.store(false, Relaxed);
        shared.freezes.fetch_add(keyboard.freezes, Relaxed);
        if shared.stopping() {
            let _ = keyboard.send(&[[0; 3]; LEDS]);
        }
    }
}

/// Runs until it is told to stop, or the keyboard or sound device goes away.
fn play(shared: &Shared, keyboard: &mut Keyboard, sound: &mut Loopback) {
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let (mut analyser, mut effects) = (Analyser::new(sound.rate), Effects::new(seed));
    let mut ripples = Ripples::default();
    let mut quiet = Quiet::default();
    let mut pace = Pace::new();
    let (mut screen, mut screen_tried): (Option<Screen>, Option<Instant>) = (None, None);
    let (mut ctrl_held, mut volume, mut volume_shown) = (0.0, sound.volume(), 0.0);
    let (mut previous, mut counted, mut frames) = (Instant::now(), Instant::now(), 0);
    let started = Instant::now();
    let mut bright = shared.level() as f64 / 100.0;
    shared.state.store(RUNNING, Relaxed);
    while !shared.stopping() {
        if !sound.is_current() || sound.read().is_err() {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(previous).as_secs_f64().min(0.2);
        previous = now;
        let delay = shared.delay_ms.load(Relaxed).min(MAX_DELAY) as usize;
        let end = sound.ring.len() - delay * sound.rate as usize / 1000;
        let beat = analyser.step(&sound.ring[end - WINDOW..end], dt);
        let is_quiet = quiet.step(analyser.level.iter().any(|l| *l > 0.02), dt);
        shared.silent.store(quiet.silence > 2.0, Relaxed);
        let effect = shared.effect.load(Relaxed);
        let palette = shared.palette(shared.theme.load(Relaxed));
        let presses = std::mem::take(&mut *shared.presses.lock().unwrap_or_else(|e| e.into_inner()));
        let rippling = effect == TYPING || (is_quiet && follows_music(effect) && shared.quiet_ripples.load(Relaxed));
        shared.rippling.store(rippling, Relaxed);
        if effect != SCREEN {
            (screen, screen_tried) = (None, None);
        }
        let mut frame = if effect == SCREEN {
            ripples = Ripples::default();
            if screen.is_none() && screen_tried.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                screen = Screen::open().ok();
                screen_tried = Some(now);
            }
            let drawn = screen.as_mut().and_then(|s| s.draw(dt).ok());
            if drawn.is_none() {
                screen = None;
            }
            shared.no_screen.store(drawn.is_none(), Relaxed);
            drawn.unwrap_or([[0; 3]; LEDS])
        } else if rippling {
            presses.into_iter().for_each(|key| ripples.press(key));
            let mut frame = [[0; 3]; LEDS];
            ripples.draw(&mut frame, dt, palette);
            frame
        } else {
            ripples = Ripples::default();
            effects.draw(effect, &analyser, beat, dt, palette)
        };
        if let Some((elapsed, length)) = shared.timer() {
            extras::timer(&mut frame, palette, shared.timer_fill.load(Relaxed), elapsed.as_secs_f64(), length.as_secs_f64());
        }
        if let Some(age) = shared.alerts().age(Instant::now()) {
            alerts::draw(&mut frame, age);
        }
        if shared.claude_lights.load(Relaxed) {
            let doing = shared.claude.lock().unwrap_or_else(|e| e.into_inner()).show(Instant::now(), idle());
            if doing != Show::Nothing {
                // The top row, unless the timer is using it.
                let taken = shared.timer_left().is_some() && shared.timer_fill.load(Relaxed) == 0;
                claude::draw(&mut frame, doing, started.elapsed().as_secs_f64(), if taken { 4 } else { 5 });
            }
        }
        let level = sound.volume();
        volume_shown = if level != volume { 1.5 } else { volume_shown - dt };
        volume = level;
        if let (true, true, Some(level)) = (volume_shown > 0.0, shared.volume_bar.load(Relaxed), level) {
            extras::volume(&mut frame, palette, level as f64);
        }
        // Only asks about Ctrl and Alt. AltGr counts as both, and types letters rather than shortcuts.
        let down = |key: i32| unsafe { GetAsyncKeyState(key) } < 0;
        let ctrl = down(VK_CONTROL.0 as i32) && !down(VK_MENU.0 as i32);
        ctrl_held = if ctrl { ctrl_held + dt } else { 0.0 };
        // A quick Ctrl+C should not flash the whole board.
        let showing = ctrl_held > 0.3 && shared.shortcuts.load(Relaxed);
        shared.showing_shortcuts.store(showing, Relaxed);
        if showing {
            frame = extras::shortcuts(palette);
        }
        // The preview stays bright, or it would be hard to see at night.
        shared.show(frame);
        bright = night::fade(bright, shared.level() as f64 / 100.0, dt);
        let frame = night::dim(frame, bright);
        if !pace.send(&frame, pace::held(), Instant::now()) {
            std::thread::sleep(SKIPPED);
        } else if keyboard.send(&frame).is_err() {
            return;
        } else {
            shared.frames.fetch_add(1, Relaxed);
            frames += 1;
        }
        shared.beats.fetch_add(beat as u32, Relaxed);
        let elapsed = counted.elapsed().as_secs_f64();
        if elapsed >= 1.0 {
            shared.fps.store((frames as f64 / elapsed).round() as u32, Relaxed);
            (counted, frames) = (Instant::now(), 0);
        }
    }
}
