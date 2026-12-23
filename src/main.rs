//! RK Music Lights: makes an RK84N RGB keyboard follow the music.
//! Closing the window leaves it running in the tray.
//!
//! `--tray` starts without opening the window.
//! `--claude EVENT` passes on what Claude Code is doing, then exits. See `claude.rs`.
//! `rk-music-lights.exe --test SECONDS [MODE]` runs without the tray and prints a report.
#![windows_subsystem = "windows"]

mod alerts;
mod analysis;
mod audio;
mod claude;
mod draw;
mod effects;
mod engine;
mod extras;
mod keyboard;
mod layout;
mod night;
mod pace;
mod rkapp;
mod screen;
mod settings;
mod typing;
mod window;

use effects::{follows_music, CUSTOM, NAMES, THEMES, TYPING};
use engine::{Shared, MAX_DELAY};
use extras::FILLS;
use settings::Settings;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: PCWSTR = w!("RK Music Lights");
const CLASS: PCWSTR = w!("RKMusicLights");
const TRAY_MESSAGE: u32 = WM_APP + 1;
const SHOW_MESSAGE: u32 = WM_APP + 2;
const CLAUDE_MESSAGE: u32 = WM_APP + 3;
const CHECK_TIMER: usize = 1;
const DONE_TIMER: usize = 3;
const MINUTE: u64 = 60;
const DELAYS: [u32; 7] = [0, 50, 100, 150, 200, 250, 300];

const MENU_EFFECT: usize = 100;
const MENU_DELAY: usize = 200;
const MENU_EARLIER: usize = 300;
const MENU_LATER: usize = 301;
const MENU_PAUSE: usize = 302;
const MENU_AUTOSTART: usize = 303;
const MENU_QUIT: usize = 304;
const MENU_OPEN: usize = 305;
const MENU_QUIET: usize = 310;
const MENU_SHORTCUTS: usize = 311;
const MENU_VOLUME: usize = 312;
const MENU_TIMER_LESS: usize = 313;
const MENU_TIMER_MORE: usize = 314;
const MENU_TIMER: usize = 315;
const MENU_CLAUDE: usize = 317;
const MENU_ALERTS: usize = 318;
const MENU_TAB: usize = 320;
const MENU_DIMMER: usize = 330;
const MENU_BRIGHTER: usize = 331;
const MENU_NIGHT: usize = 332;
const MENU_NIGHT_HOURS: usize = 333;
const MENU_THEME: usize = 400;
const MENU_COLOUR: usize = 410;
const MENU_FILL: usize = 420;
/// One for each hour, then one for each of `night::LEVELS`, then 10% to 100% brightness.
const MENU_NIGHT_FROM: usize = 430;
const MENU_NIGHT_TO: usize = 454;
const MENU_NIGHT_LEVEL: usize = 480;
const MENU_BRIGHTNESS: usize = 487;
const MENU_ALERTS_OFF: usize = 498;
const MENU_ALERTS_ANY: usize = 499;
/// The last id range: one for each app in `LISTED`.
const MENU_ALERT_APP: usize = 500;

// From Windows' shell hook. The high bit marks a window that is blinking or full screen.
const APP_OPENED: usize = 4;
const APP_OPENED_FULL: usize = 0x8004;
const APP_BLINKED: usize = 0x8006;

static SHARED: Shared = Shared::new();
static CONFLICT: AtomicBool = AtomicBool::new(false);
static TOLD_ABOUT_TRAY: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static SHELL_HOOK: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The apps in the menu that was opened last.
    static LISTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WATCHER: RefCell<rkapp::Watcher> = RefCell::default();
    static HELD: RefCell<typing::Keys> = const { RefCell::new(typing::Keys::new()) };
}

fn status() -> String {
    if CONFLICT.load(Relaxed) {
        return "Turn Music OFF in the RK app".into();
    }
    let waiting = SHARED.alerts().names();
    if !waiting.is_empty() {
        return format!("{waiting} wants you");
    }
    match SHARED.state.load(Relaxed) {
        engine::RUNNING => format!("{} - {} fps", NAMES[SHARED.effect.load(Relaxed)], SHARED.fps.load(Relaxed)),
        engine::NO_KEYBOARD => "Keyboard not found (plug in by USB)".into(),
        engine::NO_SOUND => "No sound device found".into(),
        engine::PAUSED => "Lights off".into(),
        _ => "Starting".into(),
    }
}

/// Four bars in the effect colours, drawn in code so no icon file is needed.
fn icon() -> Result<HICON> {
    const SIZE: usize = 32;
    let bars = [(14, [80, 80, 255]), (26, [40, 200, 255]), (20, [120, 230, 60]), (10, [255, 120, 160])];
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for (i, (height, bgr)) in bars.into_iter().enumerate() {
        for y in SIZE - 3 - height..SIZE - 3 {
            for x in 2 + i * 7..8 + i * 7 {
                let p = (y * SIZE + x) * 4;
                pixels[p..p + 3].copy_from_slice(&bgr);
                pixels[p + 3] = 255;
            }
        }
    }
    let mask = [0u8; SIZE * SIZE / 8];
    unsafe { CreateIcon(None, SIZE as i32, SIZE as i32, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
}

fn copy_text(to: &mut [u16], text: &str) {
    let room = to.len() - 1;
    for (slot, c) in to[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = c;
    }
}

fn tray(window: HWND, action: NOTIFY_ICON_MESSAGE, notice: Option<&str>) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MESSAGE,
        ..Default::default()
    };
    copy_text(&mut data.szTip, &format!("RK Music Lights: {}", status()));
    if action == NIM_ADD {
        if let Ok(icon) = icon() {
            data.hIcon = icon;
            data.uFlags |= NIF_ICON;
        }
    }
    if let Some(text) = notice {
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_text(&mut data.szInfoTitle, "RK Music Lights");
        copy_text(&mut data.szInfo, text);
    }
    unsafe {
        let _ = Shell_NotifyIconW(action, &data);
        if !data.hIcon.is_invalid() {
            let _ = DestroyIcon(data.hIcon);
        }
    }
}

fn show_menu(window: HWND) -> Result<()> {
    let tick = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let (effect, delay) = (SHARED.effect.load(Relaxed), SHARED.delay_ms.load(Relaxed));
    unsafe {
        let [menu, modes, themes, delays, extras, timer] =
            [CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?, CreatePopupMenu()?];
        for (i, name) in NAMES.iter().enumerate() {
            AppendMenuW(modes, tick(i == effect), MENU_EFFECT + i, &HSTRING::from(format!("&{} {name}", i + 1)))?;
        }
        for (i, (name, _)) in THEMES.iter().enumerate() {
            AppendMenuW(themes, tick(i == SHARED.theme.load(Relaxed)), MENU_THEME + i, &HSTRING::from(*name))?;
        }
        for (i, ms) in DELAYS.into_iter().enumerate() {
            AppendMenuW(delays, tick(ms == delay), MENU_DELAY + i, &HSTRING::from(format!("{ms} ms")))?;
        }
        AppendMenuW(delays, MF_SEPARATOR, 0, None)?;
        AppendMenuW(delays, MF_STRING, MENU_EARLIER, w!("10 ms earlier"))?;
        AppendMenuW(delays, MF_STRING, MENU_LATER, w!("10 ms later"))?;
        for (id, on, name) in [
            (MENU_CLAUDE, &SHARED.claude_lights, w!("&Claude progress")),
            (MENU_SHORTCUTS, &SHARED.shortcuts, w!("&Shortcut keys on Ctrl")),
            (MENU_VOLUME, &SHARED.volume_bar, w!("&Volume bar")),
            (MENU_QUIET, &SHARED.quiet_ripples, w!("&Ripples when quiet")),
        ] {
            AppendMenuW(extras, tick(on.load(Relaxed)), id, name)?;
        }
        AppendMenuW(extras, MF_POPUP, window::alerts_menu()?.0 as usize, w!("&App alerts"))?;
        AppendMenuW(timer, MF_STRING, MENU_TIMER, &HSTRING::from(window::timer_action()))?;
        AppendMenuW(timer, MF_POPUP, window::fills_menu()?.0 as usize, w!("&Keys that fill up"))?;

        AppendMenuW(menu, MF_GRAYED, 0, &HSTRING::from(status()))?;
        AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("&Open window"))?;
        AppendMenuW(menu, tick(!SHARED.paused.load(Relaxed)), MENU_PAUSE, w!("&Lights on"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        AppendMenuW(menu, MF_POPUP, modes.0 as usize, w!("&Mode"))?;
        AppendMenuW(menu, MF_POPUP, themes.0 as usize, w!("&Colours"))?;
        AppendMenuW(menu, MF_POPUP, timer.0 as usize, w!("&Timer"))?;
        AppendMenuW(menu, MF_POPUP, extras.0 as usize, w!("&Extras"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        let (levels, now) = (CreatePopupMenu()?, SHARED.brightness.load(Relaxed));
        for i in 0..10 {
            let percent = (i as u32 + 1) * 10;
            AppendMenuW(levels, tick(percent == now), MENU_BRIGHTNESS + i, &HSTRING::from(format!("{percent}%")))?;
        }
        AppendMenuW(menu, MF_POPUP, levels.0 as usize, &HSTRING::from(format!("&Brightness: {now}%")))?;
        AppendMenuW(menu, tick(SHARED.night.load(Relaxed)), MENU_NIGHT, w!("&Night mode"))?;
        AppendMenuW(menu, MF_POPUP, delays.0 as usize, &HSTRING::from(format!("Light &delay: {delay} ms")))?;
        AppendMenuW(menu, tick(settings::starts_with_windows()), MENU_AUTOSTART, w!("&Start with Windows"))?;
        AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("&Quit"))?;

        let mut at = POINT::default();
        GetCursorPos(&mut at)?;
        // Without this the menu stays open when you click elsewhere.
        let _ = SetForegroundWindow(window);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, at.x, at.y, 0, window, None);
        DestroyMenu(menu)
    }
}

/// Only lets key presses in while something can draw ripples from them.
fn update_listening(window: HWND) {
    let on = match SHARED.effect.load(Relaxed) {
        TYPING => true,
        effect => follows_music(effect) && SHARED.quiet_ripples.load(Relaxed),
    };
    if LISTENING.swap(on, Relaxed) == on {
        return;
    }
    HELD.with_borrow_mut(|k| *k = typing::Keys::new());
    if typing::listen(window, on).is_err() {
        tray(window, NIM_MODIFY, Some("Windows did not allow typing ripples to change. Try restarting the app."));
    }
}

fn start_or_stop_timer(window: HWND) {
    let next = match SHARED.timer_left() {
        Some(_) => None,
        None => Some((Instant::now(), Duration::from_secs(SHARED.timer_minutes.load(Relaxed) as u64 * MINUTE))),
    };
    *SHARED.timer.lock().unwrap_or_else(|e| e.into_inner()) = next;
    unsafe {
        match next {
            // Slightly late, so the timer has really ended when the message arrives.
            Some((_, length)) => {
                SetTimer(window, DONE_TIMER, length.as_millis() as u32 + 50, None);
            }
            None => {
                let _ = KillTimer(window, DONE_TIMER);
            }
        }
    }
}

fn choose(window: HWND, item: usize) {
    let delay = SHARED.delay_ms.load(Relaxed);
    match item {
        MENU_EARLIER => SHARED.delay_ms.store(delay.saturating_sub(10), Relaxed),
        MENU_LATER => SHARED.delay_ms.store((delay + 10).min(MAX_DELAY), Relaxed),
        MENU_PAUSE => {
            SHARED.paused.fetch_xor(true, Relaxed);
        }
        MENU_QUIET => {
            SHARED.quiet_ripples.fetch_xor(true, Relaxed);
            update_listening(window);
        }
        MENU_SHORTCUTS => {
            SHARED.shortcuts.fetch_xor(true, Relaxed);
        }
        MENU_VOLUME => {
            SHARED.volume_bar.fetch_xor(true, Relaxed);
        }
        MENU_CLAUDE => {
            SHARED.claude_lights.fetch_xor(true, Relaxed);
        }
        MENU_TIMER_LESS | MENU_TIMER_MORE => {
            let minutes = SHARED.timer_minutes.load(Relaxed);
            // Single minutes up to 5, then steps of 5.
            let next = match item {
                MENU_TIMER_MORE => minutes + if minutes < 5 { 1 } else { 5 },
                _ => minutes - if minutes <= 5 { 1 } else { 5 },
            };
            SHARED.timer_minutes.store(next.clamp(*settings::TIMER.start(), *settings::TIMER.end()), Relaxed);
        }
        MENU_TIMER => start_or_stop_timer(window),
        i if (MENU_TAB..MENU_TAB + 4).contains(&i) => return window::open_tab(window, i - MENU_TAB),
        MENU_DIMMER | MENU_BRIGHTER => {
            let now = SHARED.brightness.load(Relaxed);
            let next = if item == MENU_BRIGHTER { now + 10 } else { now - 10 };
            SHARED.brightness.store(next.clamp(*night::BRIGHTNESS.start(), *night::BRIGHTNESS.end()), Relaxed);
        }
        MENU_NIGHT => {
            SHARED.night.fetch_xor(true, Relaxed);
        }
        MENU_NIGHT_HOURS => {
            let _ = window::show_under(window, MENU_NIGHT_HOURS, window::night_menu());
            return;
        }
        i if (MENU_NIGHT_FROM..MENU_NIGHT_FROM + 24).contains(&i) => SHARED.night_hours[0].store((i - MENU_NIGHT_FROM) as u32, Relaxed),
        i if (MENU_NIGHT_TO..MENU_NIGHT_TO + 24).contains(&i) => SHARED.night_hours[1].store((i - MENU_NIGHT_TO) as u32, Relaxed),
        i if (MENU_NIGHT_LEVEL..MENU_NIGHT_LEVEL + night::LEVELS.len()).contains(&i) => {
            SHARED.night_level.store(night::LEVELS[i - MENU_NIGHT_LEVEL], Relaxed)
        }
        i if (MENU_BRIGHTNESS..MENU_BRIGHTNESS + 10).contains(&i) => {
            SHARED.brightness.store((i - MENU_BRIGHTNESS + 1) as u32 * 10, Relaxed)
        }
        MENU_ALERTS => {
            let _ = window::show_under(window, MENU_ALERTS, window::alerts_menu());
            return;
        }
        MENU_ALERTS_OFF => SHARED.alerts().set(Vec::new()),
        MENU_ALERTS_ANY => SHARED.alerts().set(vec![alerts::ANY.into()]),
        i if i >= MENU_ALERT_APP => {
            let Some(app) = LISTED.with_borrow(|l| l.get(i - MENU_ALERT_APP).cloned()) else { return };
            SHARED.alerts().toggle(&app);
        }
        i if (MENU_FILL..MENU_FILL + FILLS.len()).contains(&i) => SHARED.timer_fill.store(i - MENU_FILL, Relaxed),
        MENU_AUTOSTART => {
            if !settings::set_start_with_windows(!settings::starts_with_windows()) {
                tray(window, NIM_MODIFY, Some("Windows did not allow changing the startup setting."));
            }
        }
        MENU_OPEN => return window::show(window),
        MENU_QUIT => {
            let _ = unsafe { DestroyWindow(window) };
            return;
        }
        i if (MENU_EFFECT..MENU_EFFECT + NAMES.len()).contains(&i) => {
            SHARED.effect.store(i - MENU_EFFECT, Relaxed);
            update_listening(window);
        }
        i if (MENU_THEME..MENU_THEME + THEMES.len()).contains(&i) => SHARED.theme.store(i - MENU_THEME, Relaxed),
        i if (MENU_COLOUR..MENU_COLOUR + 2).contains(&i) => {
            let which = i - MENU_COLOUR;
            let Some(picked) = window::pick_colour(window, SHARED.custom_colour(which)) else { return };
            SHARED.custom[which].store(picked, Relaxed);
            SHARED.theme.store(CUSTOM, Relaxed);
        }
        i if (MENU_DELAY..MENU_DELAY + DELAYS.len()).contains(&i) => {
            SHARED.delay_ms.store(DELAYS[i - MENU_DELAY], Relaxed)
        }
        _ => return,
    }
    settings::save(&Settings {
        effect: SHARED.effect.load(Relaxed),
        delay_ms: SHARED.delay_ms.load(Relaxed),
        theme: SHARED.theme.load(Relaxed),
        custom: [0, 1].map(|i: usize| SHARED.custom[i].load(Relaxed)),
        quiet_ripples: SHARED.quiet_ripples.load(Relaxed),
        shortcuts: SHARED.shortcuts.load(Relaxed),
        volume_bar: SHARED.volume_bar.load(Relaxed),
        claude: SHARED.claude_lights.load(Relaxed),
        alerts: SHARED.alerts().apps.clone(),
        brightness: SHARED.brightness.load(Relaxed),
        night: SHARED.night.load(Relaxed),
        night_from: SHARED.night_hours[0].load(Relaxed),
        night_to: SHARED.night_hours[1].load(Relaxed),
        night_level: SHARED.night_level.load(Relaxed),
        timer_minutes: SHARED.timer_minutes.load(Relaxed),
        timer_fill: SHARED.timer_fill.load(Relaxed),
    });
    window::refresh(window);
}

/// Windows tells the app when any app blinks on the taskbar or comes to the front.
fn shell_event(window: HWND, event: usize, about: HWND) {
    // Windows blinks this app too, when it may not open in front of what you are doing.
    if about == window {
        return;
    }
    let Some(app) = alerts::app_of(about) else { return };
    match event {
        APP_OPENED | APP_OPENED_FULL => SHARED.alerts().opened(&app),
        APP_BLINKED if about != unsafe { GetForegroundWindow() } => {
            SHARED.alerts().blinked(about.0 as isize, app, alerts::just_started(about), Instant::now())
        }
        _ => {}
    }
}

fn check(window: HWND) {
    // Also catches an app that was opened without Windows saying so.
    let front = alerts::app_of(unsafe { GetForegroundWindow() });
    SHARED.alerts().tidy(|w, app| front.as_deref() != Some(app) && unsafe { IsWindow(HWND(w as *mut _)) }.as_bool());
    let on = WATCHER.with_borrow_mut(|w| w.music_mode_on());
    let was = CONFLICT.swap(on, Relaxed);
    let warn = on && !was;
    tray(
        window,
        NIM_MODIFY,
        warn.then_some("RK's own Music mode seems to be on. Turn it off in the RK app, or the lights will freeze."),
    );
}

extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        TRAY_MESSAGE if l.0 as u32 == WM_LBUTTONUP => window::show(window),
        SHOW_MESSAGE => window::show(window),
        CLAUDE_MESSAGE => {
            SHARED.claude.lock().unwrap_or_else(|e| e.into_inner()).hear(w.0, l.0 as u64, Instant::now())
        }
        TRAY_MESSAGE if l.0 as u32 == WM_RBUTTONUP => {
            let _ = show_menu(window);
        }
        WM_COMMAND => choose(window, w.0 & 0xFFFF),
        WM_TIMER if w.0 == window::PREVIEW_TIMER => window::tick(window),
        WM_TIMER if w.0 == DONE_TIMER => {
            let _ = unsafe { KillTimer(window, DONE_TIMER) };
            tray(window, NIM_MODIFY, Some(&format!("Your {}-minute timer is done.", SHARED.timer_minutes.load(Relaxed))));
            window::refresh(window);
        }
        WM_TIMER => check(window),
        WM_INPUT => {
            if let Some(key) = HELD.with_borrow_mut(|k| k.pressed(l)) {
                SHARED.press(key);
            }
            // Windows wants every WM_INPUT passed on for clean-up.
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
        WM_PAINT => window::paint(window),
        WM_ERASEBKGND => return LRESULT(1),
        WM_DRAWITEM => window::paint_button(unsafe { &*(l.0 as *const DRAWITEMSTRUCT) }),
        WM_CLOSE => {
            window::hide(window);
            if !TOLD_ABOUT_TRAY.swap(true, Relaxed) {
                tray(window, NIM_MODIFY, Some("Still running here. Click this icon to open the window again."));
            }
        }
        WM_DESTROY => {
            tray(window, NIM_DELETE, None);
            unsafe { PostQuitMessage(0) };
        }
        m if m != 0 && m == SHELL_HOOK.load(Relaxed) => shell_event(window, w.0, HWND(l.0 as *mut _)),
        // Explorer restarted, so the icon has to be added again.
        m if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => tray(window, NIM_ADD, None),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn run_app(open_window: bool) -> Result<()> {
    unsafe {
        // Sharp text on scaled displays. If it fails the window is only blurrier.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let instance = GetModuleHandleW(None)?;
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hIcon: icon()?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = window::create(CLASS, instance.into())?;
        SHELL_HOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Relaxed);
        // Without it only the alerts are missing.
        let _ = RegisterShellHookWindow(window);
        tray(window, NIM_ADD, None);
        SetTimer(window, CHECK_TIMER, 3000, None);
        update_listening(window);
        if open_window {
            window::show(window);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            // Number keys pick a mode, like in the menu.
            let digit = message.wParam.0.wrapping_sub('1' as usize);
            if message.message == WM_KEYDOWN && digit < NAMES.len() {
                choose(window, MENU_EFFECT + digit);
            } else if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

fn test_run(seconds: u64) {
    std::thread::sleep(Duration::from_secs(seconds));
    let count = |c: &AtomicU32| c.load(Relaxed);
    let (frames, beats) = (count(&SHARED.frames), count(&SHARED.beats));
    let last = status();
    stop_engine();
    println!(
        "{last}: {frames} frames, {:.1} fps average, {beats} beats, {} freezes",
        frames as f64 / seconds as f64,
        count(&SHARED.freezes)
    );
}

/// Lets the last (dark) frame go out. A frozen keyboard can hold a packet for 5 seconds.
fn stop_engine() {
    SHARED.quit.store(true, Relaxed);
    for _ in 0..70 {
        if STOPPED.load(Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--claude") {
        if let Some((event, session)) = claude::report(args.get(2)) {
            unsafe {
                // With the app closed there is nobody to tell.
                if let Ok(window) = FindWindowW(CLASS, None) {
                    let _ = PostMessageW(window, CLAUDE_MESSAGE, WPARAM(event), LPARAM(session as isize));
                }
            }
        }
        return Ok(());
    }
    let test = args.get(1).filter(|a| *a == "--test").map(|_| args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10));

    // Two copies would fight over the lights.
    let _only_copy = unsafe { CreateMutexW(None, true, w!("RKMusicLights-single-instance"))? };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if test.is_some() {
            println!("already running");
        } else {
            // Show the copy that is already open instead of starting a second one.
            unsafe {
                if let Ok(window) = FindWindowW(CLASS, None) {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = PostMessageW(window, SHOW_MESSAGE, WPARAM(0), LPARAM(0));
                }
            }
        }
        return Ok(());
    }

    let mut saved = settings::load();
    if test.is_some() {
        saved.effect = args.get(3).and_then(|s| s.parse().ok()).filter(|e| (1..=NAMES.len()).contains(e)).unwrap_or(3) - 1;
    }
    // A test shows exactly the mode it was asked for.
    SHARED.quiet_ripples.store(saved.quiet_ripples && test.is_none(), Relaxed);
    SHARED.shortcuts.store(saved.shortcuts, Relaxed);
    SHARED.volume_bar.store(saved.volume_bar, Relaxed);
    SHARED.alerts().set(saved.alerts);
    SHARED.claude_lights.store(saved.claude && test.is_none(), Relaxed);
    SHARED.brightness.store(saved.brightness, Relaxed);
    SHARED.night.store(saved.night, Relaxed);
    SHARED.night_hours[0].store(saved.night_from, Relaxed);
    SHARED.night_hours[1].store(saved.night_to, Relaxed);
    SHARED.night_level.store(saved.night_level, Relaxed);
    SHARED.timer_minutes.store(saved.timer_minutes, Relaxed);
    SHARED.timer_fill.store(saved.timer_fill, Relaxed);
    SHARED.effect.store(saved.effect, Relaxed);
    SHARED.delay_ms.store(saved.delay_ms, Relaxed);
    SHARED.theme.store(saved.theme, Relaxed);
    for (slot, colour) in SHARED.custom.iter().zip(saved.custom) {
        slot.store(colour, Relaxed);
    }
    std::thread::spawn(|| {
        engine::run(&SHARED);
        STOPPED.store(true, Relaxed);
    });
    if let Some(seconds) = test {
        test_run(seconds);
        return Ok(());
    }
    let result = run_app(!args.iter().any(|a| a == "--tray"));
    stop_engine();
    result
}
