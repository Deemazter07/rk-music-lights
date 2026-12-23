//! Remembers your choices in `settings.txt` beside the .exe, and handles start-with-Windows.

use crate::alerts::{ANY, SEPARATOR};
use crate::effects::{NAMES, THEMES};
use crate::engine::MAX_DELAY;
use crate::extras::FILLS;
use crate::night::{BRIGHTNESS, LEVELS};
use std::path::PathBuf;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("RK Music Lights");

/// Timer lengths in minutes.
pub const TIMER: std::ops::RangeInclusive<u32> = 1..=120;

fn file() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("settings.txt"))
}

#[derive(Debug, PartialEq)]
pub struct Settings {
    pub effect: usize,
    pub delay_ms: u32,
    pub theme: usize,
    /// The Custom theme's colours, as 0xRRGGBB.
    pub custom: [u32; 2],
    pub quiet_ripples: bool,
    pub shortcuts: bool,
    pub volume_bar: bool,
    pub claude: bool,
    /// Apps to watch for alerts.
    pub alerts: Vec<String>,
    pub brightness: u32,
    pub night: bool,
    /// Whole hours, from 0 to 23.
    pub night_from: u32,
    pub night_to: u32,
    pub night_level: u32,
    pub timer_minutes: u32,
    pub timer_fill: usize,
}

/// Anything missing or out of range falls back to the default.
fn parse(text: &str) -> Settings {
    let get = |name: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == name).map(|p| p.1.trim());
    // Saved from 1, like the number keys.
    let choice = |name: &str, count: usize, default: usize| {
        get(name).and_then(|v| v.parse().ok()).filter(|v| (1..=count).contains(v)).unwrap_or(default) - 1
    };
    let colour = |name: &str, default: u32| {
        get(name).and_then(|v| u32::from_str_radix(v, 16).ok()).filter(|v| *v <= 0xFF_FFFF).unwrap_or(default)
    };
    let number = |name: &str, allowed: &dyn Fn(u32) -> bool, default: u32| {
        get(name).and_then(|v| v.parse().ok()).filter(|v| allowed(*v)).unwrap_or(default)
    };
    let switch = |name: &str| get(name) != Some("off");
    Settings {
        effect: choice("effect", NAMES.len(), 3),
        delay_ms: get("delay_ms").and_then(|v| v.parse().ok()).unwrap_or(0).min(MAX_DELAY),
        theme: choice("theme", THEMES.len(), 1),
        custom: [colour("colour1", 0xFF3C00), colour("colour2", 0x7800FF)],
        quiet_ripples: switch("quiet_ripples"),
        shortcuts: switch("shortcuts"),
        volume_bar: switch("volume_bar"),
        claude: switch("claude"),
        alerts: get("alerts").unwrap_or(ANY).split(SEPARATOR).filter(|a| !a.is_empty()).map(str::to_string).collect(),
        brightness: number("brightness", &|v| BRIGHTNESS.contains(&v), 100),
        // Off until asked for, unlike the other switches.
        night: get("night") == Some("on"),
        night_from: number("night_from", &|v| v < 24, 22),
        night_to: number("night_to", &|v| v < 24, 7),
        night_level: number("night_level", &|v| LEVELS.contains(&v), 30),
        timer_minutes: number("timer_minutes", &|v| TIMER.contains(&v), 25),
        timer_fill: choice("timer_fill", FILLS.len(), 1),
    }
}

fn text(s: &Settings) -> String {
    let [a, b] = s.custom;
    let (effect, theme, delay) = (s.effect + 1, s.theme + 1, s.delay_ms);
    let alerts = s.alerts.join(SEPARATOR);
    let (bright, from, to, level) = (s.brightness, s.night_from, s.night_to, s.night_level);
    let word = |on: bool| if on { "on" } else { "off" };
    let (quiet, shortcuts, volume) = (word(s.quiet_ripples), word(s.shortcuts), word(s.volume_bar));
    let (minutes, fill, claude) = (s.timer_minutes, s.timer_fill + 1, word(s.claude));
    let night = word(s.night);
    format!(
        "effect={effect}\ndelay_ms={delay}\ntheme={theme}\ncolour1={a:06X}\ncolour2={b:06X}\n\
         quiet_ripples={quiet}\nshortcuts={shortcuts}\nvolume_bar={volume}\ntimer_minutes={minutes}\ntimer_fill={fill}\nclaude={claude}\nalerts={alerts}\n\
         brightness={bright}\nnight={night}\nnight_from={from}\nnight_to={to}\nnight_level={level}\n"
    )
}

pub fn load() -> Settings {
    parse(&file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
}

pub fn save(settings: &Settings) {
    // Losing a preference is not worth interrupting the lights for.
    if let Some(f) = file() {
        let _ = std::fs::write(f, text(settings));
    }
}

/// `--tray` starts it quietly, without opening the window.
fn command() -> Option<HSTRING> {
    Some(HSTRING::from(format!("\"{}\" --tray", std::env::current_exe().ok()?.display())))
}

/// True only if Windows would start this copy of the app.
pub fn starts_with_windows() -> bool {
    let mut value = [0u16; 1024];
    let mut size = std::mem::size_of_val(&value) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let len = value.iter().position(|c| *c == 0).unwrap_or(0);
    found.is_ok() && command().is_some_and(|c| c.as_wide() == &value[..len])
}

pub fn set_start_with_windows(on: bool) -> bool {
    unsafe {
        if !on {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME).is_ok();
        }
        let Some(command) = command() else { return false };
        let wide: Vec<u16> = command.as_wide().iter().copied().chain([0]).collect();
        let bytes = (wide.len() * 2) as u32;
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, REG_SZ.0, Some(wide.as_ptr().cast()), bytes).is_ok()
    }
}

#[test]
fn bad_settings_fall_back() {
    let default = parse("");
    assert_eq!((default.effect, default.delay_ms, default.theme), (2, 0, 0));
    assert_eq!(parse("effect=0\ndelay_ms=-4\ntheme=9\ncolour1=red\ncolour2=1FFFFFF\ntimer_minutes=0\ntimer_fill=9\nbrightness=0\nnight_from=24\nnight_level=35\njunk"), default);
    assert_eq!(parse("delay_ms=5000").delay_ms, MAX_DELAY);
    let old = parse("effect=8\ndelay_ms=150\ntyping=0\n");
    assert_eq!((old.effect, old.delay_ms, old.theme), (7, 150, 0));
    let mine = || Settings { effect: 5, delay_ms: 20, theme: 5, custom: [0x00000A, 0xFFFFFF], ..parse("") };
    let mine = || Settings { brightness: 60, night: true, night_from: 0, night_to: 23, night_level: 0, ..mine() };
    let mine = || Settings { quiet_ripples: false, volume_bar: false, claude: false, timer_minutes: 50, timer_fill: 3, ..mine() };
    for alerts in [vec![], vec!["a b.exe".to_string(), "c.exe".to_string()]] {
        let mine = Settings { alerts, ..mine() };
        assert_eq!(parse(&text(&mine)), mine);
    }
}
