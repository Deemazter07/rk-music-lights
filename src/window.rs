//! The app window. The keyboard is the main thing and always on show. What changes it is split over
//! tabs, so only one kind of choice is on screen at a time.

use crate::alerts;
use crate::draw::{self, Align, Area, Canvas, Colour, Style};
use crate::effects::{NAMES, SCREEN, THEMES};
use crate::extras::SHORTCUTS;
use crate::night::LEVELS;
use crate::layout::{CODES, KEYS, SHAPES};
use crate::*;
use std::sync::atomic::AtomicUsize;
use std::sync::OnceLock;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

pub const PREVIEW_TIMER: usize = 2;
const FIRE: usize = 5;
const MENU_COLOUR_2: usize = MENU_COLOUR + 1;

const WIDTH: f32 = 748.0;
const HEIGHT: f32 = 656.0;
const HEADER: Area = [24.0, 14.0, 560.0, 64.0];
const BOARD: Area = [24.0, 72.0, 724.0, 345.0];
/// Where each line of the Settings tab starts, and how far apart they are.
const LINES: f32 = 410.0;
const LINE: f32 = 45.0;
const TIMER_VALUE: Area = [72.0, 440.0, 220.0, 500.0];

const TABS: [&str; 4] = ["Lights", "Timer", "Extras", "Settings"];
const LIGHTS: usize = 0;
const TIMER: usize = 1;
const EXTRAS: usize = 2;
const SETTINGS: usize = 3;
/// Always on show, whichever tab is open.
const ALWAYS: usize = TABS.len();
static OPEN_TAB: AtomicUsize = AtomicUsize::new(LIGHTS);

/// The switches, in the order they are listed.
const SWITCHES: [usize; 5] = [MENU_CLAUDE, MENU_ALERTS, MENU_SHORTCUTS, MENU_VOLUME, MENU_QUIET];

// The desk, the keyboard's case, its keycaps, and raised controls.
const MAT: Colour = [32, 44, 57];
const CASE: Colour = [17, 25, 34];
const KEYCAP: Colour = [47, 62, 77];
const RAISED: Colour = [45, 60, 75];
const HOVER: Colour = [58, 76, 94];
const TEXT: Colour = [236, 242, 246];
const QUIET: Colour = [169, 186, 199];
const WARNING: Colour = [255, 196, 92];

/// What each mode looks like on a tiny keyboard: `.` is off, 1 to 3 is dim to bright.
const PICTURES: [[&str; 3]; NAMES.len()] = [
    ["3...2..", "33.32..", "3333333"],
    ["...3...", "..333..", "3333333"],
    ["1233321", "1233321", "1233321"],
    [".33333.", "3..1..3", ".33333."],
    ["3.3..33", "2.23.2.", ".1.2..1"],
    ["...1...", ".12.21.", "2333332"],
    ["3...1.3", ".1.3...", "..3..12"],
    ["..222..", ".2.3.2.", "..222.."],
    ["3333333", "3.....3", "3333333"],
];

/// The timer's fills, half done, in the same style.
const FILL_PICTURES: [([&str; 3], &str); FILLS.len()] = [
    (["3333...", ".......", "......."], "Top row"),
    ([".......", "3333...", "......."], "Number row"),
    (["3333...", "3333...", "3333..."], "Left to right"),
    ([".......", "333....", "3333333"], "Row by row"),
];

thread_local! {
    static HOVERED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The display scaling, or a little less if the window would not fit on the screen.
fn scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| unsafe {
        let mut work = RECT::default();
        let room = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&mut work as *mut RECT).cast()), Default::default());
        let wanted = GetDpiForSystem() as f32 / 96.0;
        // The title bar needs about 40.
        let most = (work.bottom - work.top) as f32 / (HEIGHT + 40.0);
        if room.is_ok() && most > 0.0 { wanted.min(most) } else { wanted }
    })
}

fn pixels(area: Area) -> RECT {
    let [left, top, right, bottom] = area.map(|v| (v * scale()).round() as i32);
    RECT { left, top, right, bottom }
}

/// A control on the Settings tab.
fn line(number: usize, left: f32, right: f32) -> Area {
    let y = LINES + number as f32 * LINE;
    [left, y + 1.0, right, y + 37.0]
}

/// (menu id, tab, position); what they say comes from `label`.
fn buttons() -> Vec<(usize, usize, Area)> {
    let mut all = Vec::new();
    for i in 0..TABS.len() {
        let x = 24.0 + i as f32 * 100.0;
        all.push((MENU_TAB + i, ALWAYS, [x, 358.0, x + 96.0, 394.0]));
    }
    for i in 0..NAMES.len() {
        // Modes that do not follow the music stand apart.
        let x = 24.0 + i as f32 * 77.0 + if follows_music(i) { 0.0 } else { 13.0 };
        all.push((MENU_EFFECT + i, LIGHTS, [x, 440.0, x + 71.0, 516.0]));
    }
    for i in 0..THEMES.len() {
        let x = 24.0 + i as f32 * 101.0;
        all.push((MENU_THEME + i, LIGHTS, [x, 566.0, x + 95.0, 606.0]));
    }
    for i in 0..FILLS.len() {
        let x = 316.0 + i as f32 * 104.0;
        all.push((MENU_FILL + i, TIMER, [x, 440.0, x + 96.0, 516.0]));
    }
    for (i, id) in SWITCHES.into_iter().enumerate() {
        let y = 412.0 + i as f32 * 45.0;
        all.push((id, EXTRAS, [24.0, y, 724.0, y + 40.0]));
    }
    all.extend([
        (MENU_COLOUR, LIGHTS, [640.0, 566.0, 679.0, 606.0]),
        (MENU_COLOUR_2, LIGHTS, [685.0, 566.0, 724.0, 606.0]),
        (MENU_TIMER_LESS, TIMER, [24.0, 450.0, 64.0, 490.0]),
        (MENU_TIMER_MORE, TIMER, [228.0, 450.0, 268.0, 490.0]),
        (MENU_TIMER, TIMER, [24.0, 520.0, 268.0, 560.0]),
        (MENU_DIMMER, SETTINGS, line(0, 568.0, 604.0)),
        (MENU_BRIGHTER, SETTINGS, line(0, 688.0, 724.0)),
        (MENU_NIGHT_HOURS, SETTINGS, line(1, 440.0, 656.0)),
        (MENU_NIGHT, SETTINGS, line(1, 666.0, 732.0)),
        (MENU_EARLIER, SETTINGS, line(2, 568.0, 604.0)),
        (MENU_LATER, SETTINGS, line(2, 688.0, 724.0)),
        (MENU_AUTOSTART, SETTINGS, line(3, 666.0, 732.0)),
        (MENU_QUIT, SETTINGS, line(4, 628.0, 724.0)),
        (MENU_PAUSE, ALWAYS, [612.0, 20.0, 732.0, 56.0]),
    ]);
    all
}

pub fn open_tab(window: HWND, tab: usize) {
    OPEN_TAB.store(tab, Relaxed);
    refresh(window);
}

/// What screen readers say. Switches include their state, since the drawing shows it only visually.
fn label(id: usize) -> String {
    let state = |on: bool| if on { "on" } else { "off" };
    match id {
        MENU_EARLIER => "Light delay: 10 ms less".into(),
        MENU_LATER => "Light delay: 10 ms more".into(),
        MENU_DIMMER => format!("Brightness {}%: dimmer", SHARED.brightness.load(Relaxed)),
        MENU_BRIGHTER => format!("Brightness {}%: brighter", SHARED.brightness.load(Relaxed)),
        MENU_NIGHT => format!("Night mode: {}", state(SHARED.night.load(Relaxed))),
        MENU_NIGHT_HOURS => format!("Night mode: {}", night_choice()),
        MENU_PAUSE => format!("Lights: {}", state(!SHARED.paused.load(Relaxed))),
        MENU_AUTOSTART => format!("Start with Windows: {}", state(settings::starts_with_windows())),
        MENU_QUIET => format!("Ripples when quiet: {}", state(SHARED.quiet_ripples.load(Relaxed))),
        MENU_SHORTCUTS => format!("Shortcut keys on Ctrl: {}", state(SHARED.shortcuts.load(Relaxed))),
        MENU_VOLUME => format!("Volume bar: {}", state(SHARED.volume_bar.load(Relaxed))),
        MENU_CLAUDE => format!("Claude progress: {}", state(SHARED.claude_lights.load(Relaxed))),
        MENU_ALERTS => format!("App alerts: {}", watched()),
        MENU_TIMER_LESS => "Timer: shorter".into(),
        MENU_TIMER_MORE => "Timer: longer".into(),
        MENU_TIMER => timer_action(),
        MENU_QUIT => "Quit app".into(),
        MENU_COLOUR => "Pick first colour".into(),
        MENU_COLOUR_2 => "Pick second colour".into(),
        i if (MENU_TAB..MENU_TAB + TABS.len()).contains(&i) => {
            let tab = i - MENU_TAB;
            format!("{} tab{}", TABS[tab], if tab == OPEN_TAB.load(Relaxed) { ", open" } else { "" })
        }
        i if fill_of(i).is_some() => format!("Timer fills: {}", FILLS[i - MENU_FILL]),
        i if theme_of(i).is_some() => format!("{} colours", THEMES[i - MENU_THEME].0),
        _ => NAMES[id - MENU_EFFECT].into(),
    }
}

/// The choice of keys for the timer, for the tray menu.
pub fn fills_menu() -> Result<HMENU> {
    unsafe {
        let menu = CreatePopupMenu()?;
        for (i, name) in FILLS.into_iter().enumerate() {
            let tick = if i == SHARED.timer_fill.load(Relaxed) { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, tick, MENU_FILL + i, &HSTRING::from(name))?;
        }
        Ok(menu)
    }
}

/// Such as `22:00 to 07:00, 30%`.
fn night_choice() -> String {
    let [from, to] = [0, 1].map(|i: usize| SHARED.night_hours[i].load(Relaxed));
    let level = match SHARED.night_level.load(Relaxed) {
        0 => "off".into(),
        level => format!("{level}%"),
    };
    format!("{from:02}:00 to {to:02}:00, {level}")
}

/// When night mode starts and ends, and how far it dims.
pub fn night_menu() -> Result<HMENU> {
    let tick = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let hours = [0, 1].map(|i: usize| SHARED.night_hours[i].load(Relaxed) as usize);
    unsafe {
        let [menu, from, to, levels] = [CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?];
        for (list, first, mine, other) in [(from, MENU_NIGHT_FROM, hours[0], hours[1]), (to, MENU_NIGHT_TO, hours[1], hours[0])] {
            for hour in 0..24 {
                // A night that ends when it starts would never happen.
                let usable = if hour == other { MF_GRAYED } else { MF_ENABLED };
                AppendMenuW(list, tick(hour == mine) | usable, first + hour, &HSTRING::from(format!("{hour:02}:00")))?;
            }
        }
        for (i, level) in LEVELS.into_iter().enumerate() {
            let name = if level == 0 { "Lights off".into() } else { format!("{level}%") };
            AppendMenuW(levels, tick(level == SHARED.night_level.load(Relaxed)), MENU_NIGHT_LEVEL + i, &HSTRING::from(name))?;
        }
        AppendMenuW(menu, MF_POPUP, from.0 as usize, w!("Starts at"))?;
        AppendMenuW(menu, MF_POPUP, to.0 as usize, w!("Ends at"))?;
        AppendMenuW(menu, MF_POPUP, levels.0 as usize, w!("Dims to"))?;
        Ok(menu)
    }
}

/// Which apps are watched for alerts.
fn watched() -> String {
    match &SHARED.alerts().apps[..] {
        [] => "Off".into(),
        [any] if any == alerts::ANY => "Any app".into(),
        apps => apps.iter().map(|a| alerts::title(a)).collect::<Vec<_>>().join(", "),
    }
}

/// Off, any app, or a choice from the open apps and the ones already chosen.
pub fn alerts_menu() -> Result<HMENU> {
    let mut list = alerts::open_apps();
    let chosen = SHARED.alerts().apps.clone();
    let any = chosen.iter().any(|a| a == alerts::ANY);
    list.extend(chosen.iter().filter(|a| *a != alerts::ANY).cloned());
    list.sort();
    list.dedup();
    let tick = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        let menu = CreatePopupMenu()?;
        AppendMenuW(menu, tick(chosen.is_empty()), MENU_ALERTS_OFF, w!("Off"))?;
        AppendMenuW(menu, tick(any), MENU_ALERTS_ANY, w!("Any app"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        for (i, app) in list.iter().enumerate() {
            AppendMenuW(menu, tick(chosen.contains(app)), MENU_ALERT_APP + i, &HSTRING::from(alerts::title(app)))?;
        }
        LISTED.set(list);
        Ok(menu)
    }
}

/// Opens a menu under its button.
pub fn show_under(window: HWND, button: usize, menu: Result<HMENU>) -> Result<()> {
    unsafe {
        let mut at = RECT::default();
        GetWindowRect(GetDlgItem(window, button as i32)?, &mut at)?;
        let menu = menu?;
        let _ = TrackPopupMenu(menu, TRACK_POPUP_MENU_FLAGS(0), at.left, at.bottom, 0, window, None);
        DestroyMenu(menu)
    }
}

pub fn timer_action() -> String {
    match SHARED.timer_left() {
        Some(_) => "Stop timer".into(),
        None => format!("Start {}-minute timer", SHARED.timer_minutes.load(Relaxed)),
    }
}

fn fill_of(id: usize) -> Option<usize> {
    id.checked_sub(MENU_FILL).filter(|i| *i < FILLS.len())
}

fn theme_of(id: usize) -> Option<usize> {
    id.checked_sub(MENU_THEME).filter(|i| *i < THEMES.len())
}

/// The theme's colours from left to right.
fn theme_colours(theme: usize) -> Vec<Colour> {
    let palette = SHARED.palette(theme);
    (0..=6).map(|i| palette.across(i as f64 / 6.0, 1.0)).collect()
}

/// A headline and what to do or expect, in the user's words.
fn header() -> (String, String, bool) {
    let say = |a: &str, b: &str, ok| (a.to_string(), b.to_string(), ok);
    if CONFLICT.load(Relaxed) {
        return say("Lights are clashing", "Turn Music off in the RK Keyboard app.", false);
    }
    match SHARED.state.load(Relaxed) {
        engine::NO_KEYBOARD => say("Keyboard not found", "Plug the RK84 in with its USB cable.", false),
        engine::NO_SOUND => say("No sound device", "Connect speakers or headphones.", false),
        engine::PAUSED => say("Lights are off", "Turn them back on with the switch.", true),
        engine::RUNNING => {
            let (effect, fps) = (SHARED.effect.load(Relaxed), SHARED.fps.load(Relaxed));
            let waiting = SHARED.alerts().names();
            if !waiting.is_empty() {
                return say(NAMES[effect], &format!("Blue bottom row: open {waiting} to clear it"), true);
            }
            let doing = match effect {
                SCREEN if SHARED.no_screen.load(Relaxed) => "Windows is not sharing the screen picture right now",
                SCREEN => "Matching the colours on your main screen",
                TYPING => "Type in any app to send ripples",
                _ if SHARED.rippling.load(Relaxed) => "No music, so your typing makes ripples",
                _ if SHARED.silent.load(Relaxed) => "Waiting for sound. Play some music",
                _ => "Following your music",
            };
            let night = match SHARED.level() {
                0 if SHARED.is_night() => ". Lights off for the night",
                _ if SHARED.is_night() => ". Dimmed for the night",
                _ => "",
            };
            // Low while the lights are still or waiting for typing, which would look like a fault.
            let fps = if fps < 10 { String::new() } else { format!(" ({fps} fps)") };
            (NAMES[effect].into(), format!("{doing}{fps}{night}"), true)
        }
        _ => say("Starting", "Connecting to your keyboard.", true),
    }
}

pub fn create(class: PCWSTR, instance: HINSTANCE) -> Result<HWND> {
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    unsafe {
        let mut size = pixels([0.0, 0.0, WIDTH, HEIGHT]);
        AdjustWindowRect(&mut size, style, false)?;
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            TITLE,
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            size.right - size.left,
            size.bottom - size.top,
            None,
            None,
            instance,
            None,
        )?;
        let dark = BOOL(1);
        // Only cosmetic, and older Windows versions do not have it.
        let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const BOOL).cast(), 4);
        for (id, _, at) in buttons() {
            let r = pixels(at);
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                &HSTRING::from(label(id)),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                window,
                HMENU(id as *mut _),
                instance,
                None,
            )?;
        }
        Ok(window)
    }
}

pub fn show(window: HWND) {
    unsafe {
        refresh(window);
        let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(window);
        SetTimer(window, PREVIEW_TIMER, 33, None);
    }
}

pub fn hide(window: HWND) {
    unsafe {
        let _ = KillTimer(window, PREVIEW_TIMER);
        let _ = ShowWindow(window, SW_HIDE);
    }
}

/// Opens the standard Windows colour picker. None if it was cancelled.
pub fn pick_colour(window: HWND, start: Colour) -> Option<u32> {
    let mut saved = [COLORREF(0xFF_FFFF); 16];
    let [r, g, b] = start;
    let mut dialog = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: window,
        rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
        lpCustColors: saved.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    let picked = unsafe { ChooseColorW(&mut dialog) }.as_bool();
    let [r, g, b, _] = dialog.rgbResult.0.to_le_bytes();
    picked.then(|| u32::from_be_bytes([0, r, g, b]))
}

/// Brings labels and visible controls up to date, then redraws everything.
pub fn refresh(window: HWND) {
    let custom = SHARED.theme.load(Relaxed) == CUSTOM;
    let music = follows_music(SHARED.effect.load(Relaxed));
    let open = OPEN_TAB.load(Relaxed);
    unsafe {
        for (id, tab, _) in buttons() {
            let Ok(button) = GetDlgItem(window, id as i32) else { continue };
            let _ = SetWindowTextW(button, &HSTRING::from(label(id)));
            let shown = (tab == open || tab == ALWAYS) && (custom || !matches!(id, MENU_COLOUR | MENU_COLOUR_2));
            let _ = ShowWindow(button, if shown { SW_SHOWNA } else { SW_HIDE });
            match id {
                // The delay lines lights up with sound, so it means nothing while typing.
                MENU_EARLIER | MENU_LATER | MENU_QUIET => {
                    let _ = EnableWindow(button, music);
                }
                MENU_DIMMER | MENU_BRIGHTER => {
                    let end = if id == MENU_DIMMER { 10 } else { 100 };
                    let _ = EnableWindow(button, SHARED.brightness.load(Relaxed) != end);
                }
                MENU_TIMER_LESS | MENU_TIMER_MORE => {
                    let _ = EnableWindow(button, SHARED.timer_left().is_none());
                }
                _ => {}
            }
        }
        let _ = RedrawWindow(window, None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

pub fn tick(window: HWND) {
    unsafe {
        let _ = InvalidateRect(window, Some(&pixels(BOARD)), false);
        let _ = InvalidateRect(window, Some(&pixels(HEADER)), false);
        if SHARED.timer_left().is_some() {
            let _ = InvalidateRect(window, Some(&pixels(TIMER_VALUE)), false);
            // Its tab counts down too.
            if let Ok(tab) = GetDlgItem(window, (MENU_TAB + TIMER) as i32) {
                let _ = InvalidateRect(tab, None, false);
            }
        }
        // Highlight the button under the mouse.
        let mut mouse = POINT::default();
        let _ = GetCursorPos(&mut mouse);
        let under = WindowFromPoint(mouse);
        let id = if IsChild(window, under).as_bool() { GetDlgCtrlID(under) as usize } else { 0 };
        let before = HOVERED.replace(id);
        if before != id {
            for changed in [before, id] {
                if let Ok(button) = GetDlgItem(window, changed as i32) {
                    let _ = InvalidateRect(button, None, false);
                }
            }
        }
    }
}

fn legend(code: u8) -> String {
    match code {
        0x1B => "Esc".into(),
        0x70..=0x7B => format!("F{}", code - 0x6F),
        0x2C => "Prt".into(),
        0x13 => "Pau".into(),
        0x2E => "Del".into(),
        0x08 => "Backspace".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x21 => "PgU".into(),
        0x22 => "PgD".into(),
        0x09 => "Tab".into(),
        0x14 => "Caps".into(),
        0x0D => "Enter".into(),
        0xA0 | 0xA1 => "Shift".into(),
        0xA2 | 0xA3 => "Ctrl".into(),
        0xA4 | 0xA5 => "Alt".into(),
        0x5B => "Win".into(),
        0xFA => "Fn".into(),
        0x25 => "\u{2190}".into(),
        0x26 => "\u{2191}".into(),
        0x27 => "\u{2192}".into(),
        0x28 => "\u{2193}".into(),
        0xC0 => "`".into(),
        0xBD => "-".into(),
        0xBB => "=".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xDC => "\\".into(),
        0xBA => ";".into(),
        0xDE => "'".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        b'0'..=b'9' | b'A'..=b'Z' => (code as char).into(),
        _ => String::new(),
    }
}

fn grow([left, top, right, bottom]: Area, by: f32) -> Area {
    [left - by, top - by, right + by, bottom + by]
}

fn keyboard(c: &Canvas) {
    c.fill(BOARD, 14.0, CASE, 1.0);
    let frame = *SHARED.frame.lock().unwrap_or_else(|e| e.into_inner());
    let keys: Vec<(Area, Colour, u8)> = KEYS
        .iter()
        .zip(SHAPES)
        .zip(CODES)
        .map(|((&(led, _, row), [left, _, right, _]), code)| {
            let (left, right) = if left > 670 { (672, 701) } else { (left, right) };
            let top = BOARD[1] + 10.0 + (5 - row) as f32 * 44.0;
            ([left as f32 + 12.0, top, right as f32 + 13.0, top + 33.0], frame[led], code)
        })
        .collect();
    let naming = SHARED.showing_shortcuts.load(Relaxed);
    // Light spilling onto the case, under every key.
    for (at, light, _) in &keys {
        let power = *light.iter().max().unwrap_or(&0) as f32 / 255.0;
        if power > 0.05 {
            c.fill(grow(*at, 5.0), 10.0, *light, 0.16 * power);
            c.fill(grow(*at, 2.5), 8.0, *light, 0.22 * power);
        }
    }
    for (at, light, code) in keys {
        let face: Colour = std::array::from_fn(|i| light[i].max(KEYCAP[i]));
        c.fill(at, 5.0, face, 1.0);
        let bright = face[0] as u32 * 3 + face[1] as u32 * 6 + face[2] as u32 > 1300;
        let action = SHORTCUTS.iter().find(|s| naming && s.0 == code).map(|s| s.1.to_string());
        c.text(&action.unwrap_or_else(|| legend(code)), at, Style::Key, Align::Centre, if bright { CASE } else { TEXT });
    }
}

fn picture(c: &Canvas) {
    c.clear(MAT);
    let (title, detail, ok) = header();
    c.text(&title, [24.0, 14.0, 560.0, 42.0], Style::Heading, Align::Left, if ok { TEXT } else { WARNING });
    c.text(&detail, [24.0, 43.0, 560.0, 63.0], Style::Body, Align::Left, QUIET);
    keyboard(c);

    let section = |text: &str, x: f32, y: f32| {
        c.text(text, [x, y, x + 440.0, y + 18.0], Style::Small, Align::Left, QUIET);
    };
    // The line the tabs sit on.
    c.fill([24.0, 394.0, 724.0, 395.0], 0.0, RAISED, 1.0);
    let effect = SHARED.effect.load(Relaxed);
    match OPEN_TAB.load(Relaxed) {
        LIGHTS => {
            section("Follow the music", 24.0, 414.0);
            section("Without music", 576.0, 414.0);
            let own = "Colours (Screen takes its own from the picture)";
            section(if effect == SCREEN { own } else { "Colours" }, 24.0, 540.0);
        }
        TIMER => {
            section(if SHARED.timer_left().is_some() { "Time left" } else { "Length" }, 24.0, 414.0);
            section("Keys that fill up", 316.0, 414.0);
            let (time, style) = match SHARED.timer_left() {
                Some(left) => (clock(left), Style::Clock),
                None => (format!("{} min", SHARED.timer_minutes.load(Relaxed)), Style::Heading),
            };
            c.text(&time, TIMER_VALUE, style, Align::Centre, TEXT);
            section("The whole keyboard flashes when time is up.", 316.0, 531.0);
        }
        SETTINGS => {
            let music = follows_music(effect);
            let hint = if music { "Raise it if the lights come before the sound" } else { "Only used by modes that follow the music" };
            let start = "The lights come on by themselves when you sign in";
            let dimming = "Dims the lights at the hours you choose";
            let rows = [("Brightness", "For every light, including alerts"), ("Night mode", dimming), ("Light delay", hint), ("Start with Windows", start), ("Quit", "Closing the window keeps the lights running. This stops them")];
            for (i, (name, about)) in rows.into_iter().enumerate() {
                let y = LINES + i as f32 * LINE;
                c.text(name, [24.0, y, 540.0, y + 20.0], Style::Body, Align::Left, TEXT);
                c.text(about, [24.0, y + 20.0, 540.0, y + 38.0], Style::Small, Align::Left, QUIET);
            }
            let delay = format!("{} ms", SHARED.delay_ms.load(Relaxed));
            let bright = format!("{}%", SHARED.brightness.load(Relaxed));
            c.text(&bright, line(0, 604.0, 688.0), Style::Strong, Align::Centre, TEXT);
            c.text(&delay, line(2, 604.0, 688.0), Style::Strong, Align::Centre, if music { TEXT } else { QUIET });
        }
        // The switches say it all.
        _ => {}
    }
}

/// Minutes and seconds left, such as `4:09`.
fn clock(left: Duration) -> String {
    let seconds = left.as_secs_f64().ceil() as u32;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Draws off-screen first, so the preview does not flicker.
pub fn paint(window: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(window, &mut ps);
        let (r, all) = (ps.rcPaint, pixels([0.0, 0.0, WIDTH, HEIGHT]));
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, all.right, all.bottom);
        let before = SelectObject(dc, bitmap);
        draw::on(dc, all, scale(), picture);
        let _ = BitBlt(screen, r.left, r.top, r.right - r.left, r.bottom - r.top, dc, r.left, r.top, SRCCOPY);
        SelectObject(dc, before);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(dc);
        let _ = EndPaint(window, &ps);
    }
}

/// A card with a tiny keyboard and a name under it.
fn card(c: &Canvas, at: Area, picture: &[&str; 3], name: &str, flames: bool, lively: bool) {
    let palette = SHARED.palette(SHARED.theme.load(Relaxed));
    let (cell, gap) = (6.0, 2.5);
    let left = at[0] + (at[2] - at[0] - 7.0 * cell - 6.0 * gap) / 2.0;
    for (row, line) in picture.iter().enumerate() {
        for (col, level) in line.bytes().enumerate() {
            let (x, y) = (left + col as f32 * (cell + gap), at[1] + 15.0 + row as f32 * (cell + gap));
            let dot = [x, y, x + cell, y + cell];
            c.fill(dot, 1.5, CASE, 1.0);
            if level != b'.' {
                let power = (level - b'0') as f32 / 3.0;
                // Rainbow leaves Fire its real flame colours.
                let flames = flames && palette.0.is_none();
                let light = if flames { palette.colour(0.13 * power as f64, 1.0, 1.0) } else { palette.across(col as f64 / 6.0, 1.0) };
                c.fill(dot, 1.5, light, if lively { power } else { power * 0.6 });
            }
        }
    }
    c.text(name, [at[0], at[3] - 30.0, at[2], at[3] - 8.0], Style::Small, Align::Centre, TEXT);
}

fn switch(c: &Canvas, at: Area, text: &str, on: bool) {
    c.text(text, [at[0], at[1], at[2] - 62.0, at[3]], Style::Body, Align::Right, TEXT);
    toggle(c, at, on);
}

/// The sliding part of a switch, at the right end of `at`.
fn toggle(c: &Canvas, at: Area, on: bool) {
    let middle = (at[1] + at[3]) / 2.0;
    let track = [at[2] - 50.0, middle - 11.0, at[2] - 8.0, middle + 11.0];
    if on {
        c.blend(track, 11.0, &theme_colours(SHARED.theme.load(Relaxed)), None);
    } else {
        c.fill(track, 11.0, CASE, 1.0);
        c.outline(grow(track, -0.75), 10.0, 1.5, QUIET);
    }
    let x = if on { track[2] - 19.0 } else { track[0] + 3.0 };
    let knob = [x, middle - 8.0, x + 16.0, middle + 8.0];
    c.fill(grow(knob, 1.0), 9.0, CASE, if on { 0.6 } else { 0.0 });
    c.fill(knob, 8.0, if on { TEXT } else { QUIET }, 1.0);
}

/// A name and what it does, on one line.
fn extra(c: &Canvas, at: Area, text: &str, hint: &str, ink: Colour) {
    c.text(text, [14.0, 0.0, 170.0, at[3]], Style::Body, Align::Left, ink);
    c.text(hint, [170.0, 0.0, 580.0, at[3]], Style::Small, Align::Left, QUIET);
}

pub fn paint_button(item: &DRAWITEMSTRUCT) {
    let (id, r, state) = (item.CtlID as usize, item.rcItem, item.itemState.0);
    let has = |flag: u32| state & flag != 0;
    let at = [0.0, 0.0, (r.right - r.left) as f32 / scale(), (r.bottom - r.top) as f32 / scale()];
    let usable = !has(ODS_DISABLED.0);
    let hovered = usable && HOVERED.get() == id;
    let theme = SHARED.theme.load(Relaxed);
    let chosen = theme_of(id) == Some(theme)
        || fill_of(id) == Some(SHARED.timer_fill.load(Relaxed))
        || id == MENU_EFFECT + SHARED.effect.load(Relaxed);
    draw::on(item.hDC, r, scale(), |c| {
        c.clear(MAT);
        let back = if has(ODS_SELECTED.0) {
            CASE
        } else if hovered || chosen {
            HOVER
        } else {
            RAISED
        };
        let ink = if usable { TEXT } else { QUIET };
        match id {
            MENU_PAUSE => switch(c, at, "Lights", !SHARED.paused.load(Relaxed)),
            MENU_NIGHT => toggle(c, at, SHARED.night.load(Relaxed)),
            MENU_NIGHT_HOURS => {
                c.fill(at, 8.0, back, 1.0);
                c.text(&night_choice(), [12.0, 0.0, at[2] - 28.0, at[3]], Style::Body, Align::Left, ink);
                c.text("\u{25BE}", [at[2] - 28.0, 0.0, at[2] - 8.0, at[3]], Style::Body, Align::Centre, QUIET);
            }
            MENU_AUTOSTART => toggle(c, at, settings::starts_with_windows()),
            MENU_COLOUR | MENU_COLOUR_2 => {
                c.fill(grow(at, -1.0), 8.0, SHARED.custom_colour(id - MENU_COLOUR), 1.0);
                c.outline(grow(at, -1.0), 8.0, 1.5, if hovered { TEXT } else { QUIET });
            }
            MENU_DIMMER | MENU_BRIGHTER | MENU_EARLIER | MENU_LATER | MENU_TIMER_LESS | MENU_TIMER_MORE => {
                c.fill(at, 8.0, if usable { back } else { MAT }, 1.0);
                // Drawn, so both signs are the same size and exactly centred.
                let (x, y) = (at[2] / 2.0, at[3] / 2.0);
                c.fill([x - 6.0, y - 1.0, x + 6.0, y + 1.0], 1.0, ink, 1.0);
                if matches!(id, MENU_BRIGHTER | MENU_LATER | MENU_TIMER_MORE) {
                    c.fill([x - 1.0, y - 6.0, x + 1.0, y + 6.0], 1.0, ink, 1.0);
                }
            }
            MENU_QUIET | MENU_SHORTCUTS | MENU_VOLUME | MENU_CLAUDE => {
                c.fill(at, 8.0, if usable { back } else { MAT }, 1.0);
                let (text, hint, on) = match id {
                    MENU_QUIET if !usable => ("Ripples when quiet", "Only used by modes that follow the music", &SHARED.quiet_ripples),
                    MENU_QUIET => ("Ripples when quiet", "When the music stops, your typing makes ripples", &SHARED.quiet_ripples),
                    MENU_SHORTCUTS => ("Shortcut keys", "Hold Ctrl to light up copy, paste, undo and more", &SHARED.shortcuts),
                    MENU_CLAUDE => ("Claude progress", "Orange while it works, yellow if it needs you, green when done", &SHARED.claude_lights),
                    _ => ("Volume bar", "Fills the number row when you change the volume", &SHARED.volume_bar),
                };
                extra(c, at, text, hint, ink);
                toggle(c, [at[0], at[1], at[2] - 4.0, at[3]], usable && on.load(Relaxed));
            }
            MENU_ALERTS => {
                c.fill(at, 8.0, back, 1.0);
                extra(c, at, "App alerts", "Flashes blue when an app wants your attention", ink);
                let count = SHARED.alerts().apps.len();
                // A long list does not fit. The menu shows all of it.
                let text = if count > 1 { format!("{count} apps") } else { watched() };
                c.text(&text, [480.0, 0.0, at[2] - 34.0, at[3]], Style::Body, Align::Right, ink);
                c.text("\u{25BE}", [at[2] - 32.0, 0.0, at[2] - 12.0, at[3]], Style::Body, Align::Centre, QUIET);
            }
            i if (MENU_TAB..MENU_TAB + TABS.len()).contains(&i) => {
                let tab = i - MENU_TAB;
                let open = tab == OPEN_TAB.load(Relaxed);
                let text = match SHARED.timer_left() {
                    Some(left) if tab == TIMER => format!("Timer {}", clock(left)),
                    _ => TABS[tab].into(),
                };
                let style = if open { Style::Strong } else { Style::Body };
                c.text(&text, at, style, Align::Centre, if open || hovered { TEXT } else { QUIET });
                if open {
                    c.blend([0.0, at[3] - 3.0, at[2], at[3]], 1.5, &theme_colours(theme), None);
                }
            }
            MENU_TIMER => {
                c.fill(at, 8.0, back, 1.0);
                let text = if SHARED.timer_left().is_some() { "Stop" } else { "Start" };
                c.text(text, at, Style::Strong, Align::Centre, ink);
            }
            MENU_QUIT => {
                c.fill(at, 8.0, back, 1.0);
                c.text("Quit app", at, Style::Body, Align::Centre, ink);
            }
            _ => {
                let radius = 8.0;
                c.fill(at, radius, back, 1.0);
                if let Some(theme) = theme_of(id) {
                    c.blend([10.0, 9.0, 28.0, 27.0], 4.0, &theme_colours(theme), None);
                    c.text(THEMES[theme].0, [36.0, 0.0, at[2], at[3]], Style::Small, Align::Left, ink);
                } else if let Some(fill) = fill_of(id) {
                    let (picture, name) = &FILL_PICTURES[fill];
                    card(c, at, picture, name, false, chosen || hovered);
                } else {
                    let effect = id - MENU_EFFECT;
                    // The full name does not fit on the card.
                    let name = if effect == SCREEN { "Screen" } else { NAMES[effect] };
                    card(c, at, &PICTURES[effect], name, effect == FIRE, chosen || hovered);
                }
                if chosen {
                    c.blend(grow(at, -1.25), radius - 1.0, &theme_colours(theme), Some(2.5));
                }
            }
        }
        // Only while moving around with the keyboard.
        if has(ODS_FOCUS.0) && !has(ODS_NOFOCUSRECT.0) {
            let inside = if matches!(id, MENU_PAUSE | MENU_AUTOSTART | MENU_NIGHT) { -1.0 } else { -4.0 };
            c.outline(grow(at, inside), 6.0, 1.5, TEXT);
        }
    });
}
