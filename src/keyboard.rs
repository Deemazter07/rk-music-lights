//! Sends light frames to the RK84N over USB, the way RK's own music mode does.

use crate::effects::{Frame, LEDS};
use std::time::{Duration, Instant};
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetHidGuid, HidD_SetFeature};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::*;

const DEVICE: &str = "vid_258a&pid_00c8&mi_01&col05";
/// Pause after each packet. With less than this the keyboard sometimes hangs for 5 seconds.
const GAP: Duration = Duration::from_millis(2);
const REPORT: usize = 65;
const CHUNK: usize = REPORT - 3;

pub struct Keyboard {
    handle: HANDLE,
    pub freezes: u32,
}

/// Report ID, packet count, packet number, then 62 bytes of data.
fn packets(frame: &Frame) -> Vec<[u8; REPORT]> {
    let mut data = Vec::with_capacity(2 + LEDS * 3);
    data.extend([0x06, 0x00]);
    data.extend(frame.iter().flatten());
    let count = data.len().div_ceil(CHUNK) as u8;
    data.chunks(CHUNK)
        .enumerate()
        .map(|(i, chunk)| {
            let mut p = [0; REPORT];
            p[..3].copy_from_slice(&[0x0A, count, i as u8 + 1]);
            p[3..3 + chunk.len()].copy_from_slice(chunk);
            p
        })
        .collect()
}

fn find() -> Option<String> {
    unsafe {
        let guid = HidD_GetHidGuid();
        let mut len = 0;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &guid, PCWSTR::null(), flags) != CR_SUCCESS {
            return None;
        }
        let mut list = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut list, flags) != CR_SUCCESS {
            return None;
        }
        list.split(|c| *c == 0).map(String::from_utf16_lossy).find(|p| p.to_lowercase().contains(DEVICE))
    }
}

impl Keyboard {
    pub fn open() -> Option<Self> {
        let path = HSTRING::from(find()?);
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let handle =
            unsafe { CreateFileW(&path, access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) };
        Some(Self { handle: handle.ok()?, freezes: 0 })
    }

    pub fn send(&mut self, frame: &Frame) -> Result<()> {
        for p in packets(frame) {
            let start = Instant::now();
            let ok = unsafe { HidD_SetFeature(self.handle, p.as_ptr().cast(), REPORT as u32) };
            if start.elapsed() > Duration::from_secs(1) {
                self.freezes += 1;
            }
            if !ok.as_bool() {
                return Err(Error::from_win32());
            }
            std::thread::sleep(GAP);
        }
        Ok(())
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

#[test]
fn packets_match_the_rk_format() {
    let mut frame = [[0; 3]; LEDS];
    frame[0] = [1, 2, 3];
    frame[LEDS - 1] = [7, 8, 9];
    let p = packets(&frame);
    assert_eq!(p.len(), 7);
    assert_eq!(p[0][..8], [0x0A, 7, 1, 0x06, 0x00, 1, 2, 3]);
    assert_eq!(p[6][..3], [0x0A, 7, 7]);
    assert_eq!(p[6][3 + 380 - 6 * 62 - 3..][..3], [7, 8, 9]);
}
