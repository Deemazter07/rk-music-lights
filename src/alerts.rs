//! Lights up when a chosen app blinks on the taskbar, until you open that app.

use crate::effects::Frame;
use crate::extras::{row, set};
use crate::layout::KEYS;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Stands for every app. Not a possible file name, and neither is anything with `|`.
pub const ANY: &str = "*";
pub const SEPARATOR: &str = "|";

const FLASH: f64 = 2.0;
/// An app that starts behind other windows blinks too, which happens a lot when the PC starts.
const SETTLED: u64 = 60;
/// Blinks closer together than this belong together.
const GAP: Duration = Duration::from_secs(5);

pub struct Alerts {
    /// File names of the apps to watch, or `ANY`.
    pub apps: Vec<String>,
    /// Windows that want attention, and their app.
    waiting: Vec<(isize, String)>,
    since: Option<Instant>,
    /// Windows that began blinking as their app started, and when they last did.
    starting: Vec<(isize, Instant)>,
}

impl Alerts {
    pub const fn new() -> Self {
        Self { apps: Vec::new(), waiting: Vec::new(), since: None, starting: Vec::new() }
    }

    pub fn watches(&self, app: &str) -> bool {
        self.apps.iter().any(|a| a == ANY || a == app)
    }

    /// Picking an app while every app is watched narrows it down to that one.
    pub fn toggle(&mut self, app: &str) {
        self.apps.retain(|a| a != ANY);
        match self.apps.iter().position(|a| a == app) {
            Some(at) => drop(self.apps.remove(at)),
            None => self.apps.push(app.into()),
        }
        self.tidy(|_, _| true);
    }

    pub fn set(&mut self, apps: Vec<String>) {
        self.apps = apps;
        self.tidy(|_, _| true);
    }

    /// Windows repeats this for every blink, so only the first one counts.
    pub fn blinked(&mut self, window: isize, app: String, just_started: bool, now: Instant) {
        self.starting.retain(|(_, last)| now.duration_since(*last) < GAP);
        if just_started || self.starting.iter().any(|(w, _)| *w == window) {
            self.starting.retain(|(w, _)| *w != window);
            return self.starting.push((window, now));
        }
        if self.watches(&app) && !self.waiting.iter().any(|(w, _)| *w == window) {
            self.waiting.push((window, app));
            self.since = Some(now);
        }
    }

    pub fn opened(&mut self, app: &str) {
        self.tidy(|_, a| a != app);
    }

    /// Keeps only the windows that `keep` allows and that are still being watched.
    pub fn tidy(&mut self, keep: impl Fn(isize, &str) -> bool) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.retain(|(window, app)| self.watches(app) && keep(*window, app));
        self.waiting = waiting;
        if self.waiting.is_empty() {
            self.since = None;
        }
    }

    /// The apps waiting for you, such as `Slack, Discord`.
    pub fn names(&self) -> String {
        let mut names: Vec<String> = self.waiting.iter().map(|(_, app)| title(app)).collect();
        names.sort();
        names.dedup();
        names.join(", ")
    }

    /// Seconds since the newest alert.
    pub fn age(&self, now: Instant) -> Option<f64> {
        self.since.map(|s| now.duration_since(s).as_secs_f64())
    }
}

/// Two flashes of the whole keyboard, then the bottom row keeps breathing.
pub fn draw(frame: &mut Frame, age: f64) {
    let light = |v: f64| [(30.0 * v) as u8, (110.0 * v) as u8, (255.0 * v) as u8];
    let pulse = |t: f64| 0.5 - 0.5 * (t * std::f64::consts::TAU).cos();
    if age < FLASH {
        for (led, _, _) in KEYS {
            frame[led] = light(pulse(age));
        }
    } else {
        for code in row(0) {
            set(frame, code, light(0.15 + 0.85 * pulse((age - FLASH) / 2.0)));
        }
    }
}

/// The file name of the app a window belongs to, such as `discord.exe`.
pub fn app_of(window: HWND) -> Option<String> {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let (mut path, mut len) = ([0u16; 1024], 1024);
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        found.ok()?;
        Some(String::from_utf16_lossy(&path[..len as usize]).rsplit('\\').next()?.to_lowercase())
    }
}

/// Whether a window's app was started less than a minute ago.
pub fn just_started(window: HWND) -> bool {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return false };
        let [mut start, mut a, mut b, mut c] = [FILETIME::default(); 4];
        let found = GetProcessTimes(process, &mut start, &mut a, &mut b, &mut c);
        let _ = CloseHandle(process);
        // In steps of 100 nanoseconds.
        let steps = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        found.is_ok() && steps(GetSystemTimeAsFileTime()).saturating_sub(steps(start)) < SETTLED * 10_000_000
    }
}

/// `discord.exe` becomes `Discord`.
pub fn title(app: &str) -> String {
    let name = app.strip_suffix(".exe").unwrap_or(app);
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// Apps with a window on the taskbar.
pub fn open_apps() -> Vec<String> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        let list = &mut *(list.0 as *mut Vec<String>);
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if IsWindowVisible(window).as_bool() && cloaked == 0 && !owned && !tool && GetWindowTextLengthW(window) > 0 {
            list.extend(app_of(window));
        }
        true.into()
    }
    let mut list: Vec<String> = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize)) };
    let own = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_lowercase()));
    // Windows Store apps all share ApplicationFrameHost, so it cannot be chosen by name.
    list.retain(|a| Some(a) != own.as_ref() && a != "explorer.exe" && a != "applicationframehost.exe");
    list
}

#[test]
fn alerts_wait_until_the_app_is_opened() {
    let now = Instant::now();
    let mut a = Alerts::new();
    a.blinked(1, "a.exe".into(), false, now);
    assert_eq!(a.age(now), None, "off");
    a.set(vec![ANY.into()]);
    a.blinked(1, "a.exe".into(), false, now);
    let later = now + Duration::from_secs(5);
    a.blinked(1, "a.exe".into(), false, later);
    assert_eq!(a.age(later), Some(5.0), "blinking again is not a new alert");
    a.blinked(2, "b.exe".into(), false, later);
    a.opened("b.exe");
    assert!(a.age(later).is_some());
    a.opened("a.exe");
    assert_eq!(a.age(later), None);
    a.toggle("a.exe");
    assert_eq!(a.apps, ["a.exe"]);
    a.blinked(2, "b.exe".into(), false, now);
    assert_eq!(a.age(now), None, "not chosen");
    a.blinked(1, "a.exe".into(), false, now);
    a.toggle("a.exe");
    assert!(a.apps.is_empty() && a.age(now).is_none(), "turning it off clears it");
    a.set(vec![ANY.into()]);
    let at = |s| now + Duration::from_secs(s);
    a.blinked(3, "c.exe".into(), true, at(0));
    a.blinked(3, "c.exe".into(), false, at(1));
    a.blinked(3, "c.exe".into(), false, at(4));
    assert_eq!(a.age(at(4)), None, "still the blinking from when it started");
    a.blinked(3, "c.exe".into(), false, at(20));
    assert_eq!((a.age(at(20)), a.names().as_str()), (Some(0.0), "C"), "a real alert");
    assert_eq!(title("discord.exe"), "Discord");
}
