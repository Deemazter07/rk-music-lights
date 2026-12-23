//! Notices which keys are pressed, for the typing ripples.
//!
//! A press becomes a position on the board and is forgotten once its ripple fades.
//! Nothing typed is stored, logged or sent, and Windows only reports keys while ripples can appear.

use crate::layout::{CODES, KEYS};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::*;

const KEY_UP: u16 = 1;
const EXTENDED: u16 = 2;

/// Starts or stops key reports. They arrive as WM_INPUT, even while another app is in front.
pub fn listen(window: HWND, on: bool) -> Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6, // keyboards
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { window } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

/// Which entry of `KEYS` a Windows key code belongs to.
fn position(code: u16, scan: u16, extended: bool) -> Option<usize> {
    // Windows reports one code for both Shift, Ctrl and Alt keys.
    let code = match (code, extended) {
        (0x10, _) if scan == 0x36 => 0xA1,
        (0x10, _) => 0xA0,
        (0x11, false) => 0xA2,
        (0x11, true) => 0xA3,
        (0x12, false) => 0xA4,
        (0x12, true) => 0xA5,
        _ => code,
    };
    CODES.iter().position(|c| *c as u16 == code)
}

pub struct Keys {
    held: [bool; KEYS.len()],
}

impl Keys {
    pub const fn new() -> Self {
        Self { held: [false; KEYS.len()] }
    }

    /// Returns a key only when it goes down, not while it repeats.
    fn update(&mut self, code: u16, scan: u16, flags: u16) -> Option<usize> {
        let key = position(code, scan, flags & EXTENDED != 0)?;
        let down = flags & KEY_UP == 0;
        let was = std::mem::replace(&mut self.held[key], down);
        (down && !was).then_some(key)
    }

    /// Handles one WM_INPUT message.
    pub fn pressed(&mut self, message: LPARAM) -> Option<usize> {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        unsafe {
            let read = GetRawInputData(
                HRAWINPUT(message.0 as *mut _),
                RID_INPUT,
                Some((&mut input as *mut RAWINPUT).cast()),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if read == u32::MAX || input.header.dwType != RIM_TYPEKEYBOARD.0 {
                return None;
            }
            let key = input.data.keyboard;
            self.update(key.VKey, key.MakeCode, key.Flags)
        }
    }
}

#[test]
fn presses_map_to_the_right_key_once() {
    let mut keys = Keys::new();
    let row_of = |k: Option<usize>| KEYS[k.unwrap()].2;
    let a = keys.update(b'A' as u16, 0x1E, 0);
    assert_eq!(row_of(a), 2);
    assert_eq!(keys.update(b'A' as u16, 0x1E, 0), None, "held key repeats");
    assert_eq!(keys.update(b'A' as u16, 0x1E, KEY_UP), None);
    assert_eq!(keys.update(b'A' as u16, 0x1E, 0), a);
    let (left, right) = (keys.update(0x10, 0x2A, 0).unwrap(), keys.update(0x10, 0x36, 0).unwrap());
    assert!(KEYS[left].1 < 0.2 && KEYS[right].1 > 0.7);
    let (left, right) = (keys.update(0x11, 0x1D, 0).unwrap(), keys.update(0x11, 0x1D, EXTENDED).unwrap());
    assert!(KEYS[left].1 < 0.1 && KEYS[right].1 > 0.7);
    assert_eq!(keys.update(0xFF, 0, 0), None);
}
