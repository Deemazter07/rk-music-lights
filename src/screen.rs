//! Reads the colours on the main screen for the Screen glow mode.
//!
//! The graphics card shrinks each picture to about 60 pixels wide, and only that is read.
//! It is never saved or sent, and nothing is captured in the other modes.

use crate::effects::{Frame, LEDS};
use crate::layout::KEYS;
use windows::core::{Error, Interface, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;

pub struct Screen {
    context: ID3D11DeviceContext,
    copies: IDXGIOutputDuplication,
    /// The full picture and its smaller versions.
    full: ID3D11Texture2D,
    shrink: ID3D11ShaderResourceView,
    /// The smaller version that gets read.
    small: ID3D11Texture2D,
    level: u32,
    size: (usize, usize),
    /// `small` has a picture that has not been read yet.
    waiting: bool,
    target: Frame,
    now: [[f64; 3]; LEDS],
}

fn main_screen() -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a)?;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                // The main screen always starts at 0, 0.
                let at = output.GetDesc()?.DesktopCoordinates;
                if (at.left, at.top) == (0, 0) {
                    return Ok((adapter, output.cast()?));
                }
            }
        }
    }
    Err(Error::from_hresult(E_FAIL))
}

impl Screen {
    pub fn open() -> Result<Self> {
        let missing = || Error::from_hresult(E_FAIL);
        let (adapter, output) = main_screen()?;
        let (mut device, mut context) = (None, None);
        let (mut full, mut small, mut shrink) = (None, None, None);
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device = device.ok_or_else(missing)?;
            let copies = output.DuplicateOutput(&device)?;
            let mode = copies.GetDesc().ModeDesc;
            let (mut width, mut height, mut level) = (mode.Width, mode.Height, 0);
            let mut shape = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 0,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            };
            device.CreateTexture2D(&shape, None, Some(&mut full))?;
            let full = full.ok_or_else(missing)?;
            device.CreateShaderResourceView(&full, None, Some(&mut shrink))?;
            while width > 64 {
                (width, height, level) = (width / 2, (height / 2).max(1), level + 1);
            }
            shape.Width = width;
            shape.Height = height;
            shape.MipLevels = 1;
            shape.Usage = D3D11_USAGE_STAGING;
            shape.BindFlags = 0;
            shape.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            shape.MiscFlags = 0;
            device.CreateTexture2D(&shape, None, Some(&mut small))?;
            Ok(Self {
                context: context.ok_or_else(missing)?,
                copies,
                full,
                shrink: shrink.ok_or_else(missing)?,
                small: small.ok_or_else(missing)?,
                level,
                size: (width as usize, height as usize),
                waiting: false,
                target: [[0; 3]; LEDS],
                now: [[0.0; 3]; LEDS],
            })
        }
    }

    /// The colours for this moment. An error means the screen changed, so open it again.
    pub fn draw(&mut self, dt: f64) -> Result<Frame> {
        self.read();
        if !self.waiting && self.capture()? {
            self.read();
        }
        // Follow within about a tenth of a second, so cuts and flicker look soft.
        let step = 1.0 - (-dt / 0.1).exp();
        for (now, target) in self.now.iter_mut().flatten().zip(self.target.iter().flatten()) {
            *now += (*target as f64 - *now) * step;
        }
        Ok(self.now.map(|key| key.map(|c| c.round() as u8)))
    }

    /// Asks the graphics card for a small copy. False if nothing on screen changed.
    fn capture(&mut self) -> Result<bool> {
        let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        unsafe {
            match self.copies.AcquireNextFrame(0, &mut info, &mut picture) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
                other => other?,
            }
            if let Some(picture) = picture {
                let picture: ID3D11Texture2D = picture.cast()?;
                self.context.CopySubresourceRegion(&self.full, 0, 0, 0, 0, &picture, 0, None);
                self.context.GenerateMips(&self.shrink);
                self.context.CopySubresourceRegion(&self.small, 0, 0, 0, 0, &self.full, self.level, None);
                self.context.Flush();
                self.waiting = true;
            }
            self.copies.ReleaseFrame()?;
        }
        Ok(true)
    }

    /// Takes the small copy if it is ready. Never waits, because a busy game would hold up the lights.
    fn read(&mut self) {
        if !self.waiting {
            return;
        }
        let (width, height) = self.size;
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            let flags = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
            if self.context.Map(&self.small, 0, D3D11_MAP_READ, flags, Some(&mut map)).is_err() {
                return;
            }
            let mut pixels = Vec::with_capacity(width * height);
            for y in 0..height {
                let line = (map.pData as *const u8).add(y * map.RowPitch as usize).cast::<[u8; 4]>();
                pixels.extend(std::slice::from_raw_parts(line, width).iter().map(|[b, g, r, _]| [*r, *g, *b]));
            }
            self.context.Unmap(&self.small, 0);
            self.target = colours(&pixels, width);
        }
        self.waiting = false;
    }
}

/// Averages the part of the picture that sits where each key does.
fn colours(pixels: &[[u8; 3]], width: usize) -> Frame {
    let height = pixels.len() / width;
    let mut frame = [[0; 3]; LEDS];
    for (led, x, row) in KEYS {
        let span = |middle: f64, reach: f64, size: usize| {
            let edge = |v: f64| (v.clamp(0.0, 1.0) * size as f64) as usize;
            let from = edge(middle - reach).min(size - 1);
            from..edge(middle + reach).max(from + 1)
        };
        let across = span(x, 1.0 / 30.0, width);
        let down = span(1.0 - (row as f64 + 0.5) / 6.0, 1.0 / 12.0, height);
        let count = (across.len() * down.len()) as f64;
        let mut sum = [0.0; 3];
        for y in down {
            for pixel in &pixels[y * width + across.start..y * width + across.end] {
                (0..3).for_each(|c| sum[c] += pixel[c] as f64);
            }
        }
        frame[led] = vivid(sum.map(|s| s / count / 255.0));
    }
    frame
}

/// Screens average out to pale colours, which look washed out on keys.
fn vivid(c: [f64; 3]) -> [u8; 3] {
    let (high, low) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    if high < 0.01 {
        return [0; 3];
    }
    let pure = (high - low) / high;
    let boosted = (pure * 1.7).min(1.0);
    // Dim lights look brighter than dim pixels, so dark parts go darker still. White is held back so web pages do not glare.
    let light = high.powf(1.4) * (0.45 + 0.55 * boosted);
    c.map(|v| {
        let share = if pure > 0.0 { (high - v) / (high - low) } else { 0.0 };
        (light * (1.0 - share * boosted) * 255.0).round() as u8
    })
}

#[test]
fn keys_take_the_colour_in_front_of_them() {
    // Red on the left, blue on the right, black along the bottom third.
    let pixels: Vec<[u8; 3]> = (0..33 * 60)
        .map(|i| match (i / 60, i % 60) {
            (22.., _) => [0; 3],
            (_, 0..30) => [255, 0, 0],
            _ => [0, 0, 255],
        })
        .collect();
    let frame = colours(&pixels, 60);
    for (led, x, row) in KEYS {
        let expected = match row {
            0 | 1 => [0; 3],
            _ if x < 0.45 => [255, 0, 0],
            _ if x > 0.55 => [0, 0, 255],
            _ => continue,
        };
        assert_eq!(frame[led], expected, "x {x} row {row}");
    }
    let [r, g, b] = vivid([0.8, 0.6, 0.6]);
    assert!(g == b && r as f64 > g as f64 * 1.6, "pale red gets stronger");
    assert!(vivid([1.0; 3])[0] < 130, "white is held back");
}
