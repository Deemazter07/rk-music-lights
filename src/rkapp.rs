//! Notices when RK's own Music mode is probably on. Two programs sending frames makes the keyboard hang.

use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

const RK_PROCESS: &str = "DeviceDriver.exe";
/// RK's music loop burns most of a CPU core (76% measured); idle it uses 0%.
const BUSY: f64 = 0.3;

fn rk_process_id() -> Option<u32> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more && found.is_none() {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(RK_PROCESS) {
                found = Some(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

/// CPU seconds the process has used so far.
fn cpu_seconds(id: u32) -> Option<f64> {
    let seconds = |t: FILETIME| (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64 / 1e7;
    unsafe {
        let process: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let (mut made, mut ended, mut kernel, mut user) = Default::default();
        let ok = GetProcessTimes(process, &mut made, &mut ended, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| seconds(kernel) + seconds(user))
    }
}

#[derive(Default)]
pub struct Watcher {
    last: Option<(u32, Instant, f64)>,
}

impl Watcher {
    /// Call every few seconds; compares CPU use since the previous call.
    pub fn music_mode_on(&mut self) -> bool {
        let now = rk_process_id().and_then(|id| Some((id, Instant::now(), cpu_seconds(id)?)));
        let busy = match (self.last, now) {
            (Some((a, t0, c0)), Some((b, t1, c1))) if a == b => (c1 - c0) / t1.duration_since(t0).as_secs_f64() > BUSY,
            _ => false,
        };
        self.last = now;
        busy
    }
}
