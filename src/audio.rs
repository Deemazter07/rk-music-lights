//! Listens to what the PC is playing (WASAPI loopback). It never opens the microphone.

use std::time::{Duration, Instant};
use windows::core::{Error, Result};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub struct Loopback {
    devices: IMMDeviceEnumerator,
    id: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    /// Some devices have no volume control.
    control: Option<IAudioEndpointVolume>,
    channels: usize,
    pub rate: u32,
    /// The last second of sound, newest last.
    pub ring: Vec<f32>,
    last: Instant,
    checked: Instant,
}

fn default_device(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, String)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let raw = device.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        Ok((device, id))
    }
}

impl Loopback {
    /// The calling thread must have COM initialised.
    pub fn open() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, id) = default_device(&devices)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let (channels, rate, bits) = ((*format).nChannels, (*format).nSamplesPerSec, (*format).wBitsPerSample);
            let started = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                format,
                None,
            );
            CoTaskMemFree(Some(format as *const _));
            started?;
            // Windows mixes in 32-bit float; anything else would be read as noise.
            if bits != 32 {
                return Err(Error::from_hresult(E_NOTIMPL));
            }
            let capture = client.GetService()?;
            client.Start()?;
            let now = Instant::now();
            Ok(Self {
                devices,
                id,
                client,
                capture,
                control: device.Activate(CLSCTX_ALL, None).ok(),
                channels: channels as usize,
                rate,
                ring: vec![0.0; rate as usize],
                last: now,
                checked: now,
            })
        }
    }

    /// False once you have switched to other speakers or headphones.
    pub fn is_current(&mut self) -> bool {
        if self.checked.elapsed() < Duration::from_secs(1) {
            return true;
        }
        self.checked = Instant::now();
        default_device(&self.devices).is_ok_and(|(_, id)| id == self.id)
    }

    /// The Windows volume from 0 to 1; muted counts as 0.
    pub fn volume(&self) -> Option<f32> {
        let control = self.control.as_ref()?;
        unsafe {
            if control.GetMute().ok()?.as_bool() {
                return Some(0.0);
            }
            control.GetMasterVolumeLevelScalar().ok()
        }
    }

    fn push(&mut self, samples: &[f32]) {
        let len = self.ring.len();
        let new = &samples[samples.len().saturating_sub(len)..];
        self.ring.copy_within(new.len().., 0);
        self.ring[len - new.len()..].copy_from_slice(new);
    }

    /// Drains everything waiting, so a slow frame never builds up lag.
    pub fn read(&mut self) -> Result<()> {
        let now = Instant::now();
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let samples: Vec<f32> = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    vec![0.0; frames as usize]
                } else {
                    std::slice::from_raw_parts(data as *const f32, frames as usize * self.channels)
                        .chunks_exact(self.channels)
                        .map(|f| f.iter().sum::<f32>() / self.channels as f32)
                        .collect()
                };
                self.capture.ReleaseBuffer(frames)?;
                self.push(&samples);
                self.last = now;
            }
        }
        // Windows sends nothing at all during silence.
        let quiet = now.duration_since(self.last);
        if quiet > Duration::from_millis(60) {
            self.push(&vec![0.0; (quiet.as_secs_f64() * self.rate as f64) as usize]);
            self.last = now;
        }
        Ok(())
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}
