//! Smooth drawing on a window or button. Coordinates are for 100% display scaling.

use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;

pub type Colour = [u8; 3];
/// Left, top, right, bottom.
pub type Area = [f32; 4];

// Ships with Windows 10 and 11, and looks like the lettering on keycaps.
const FONT: PCWSTR = w!("Bahnschrift");

#[derive(Clone, Copy)]
pub enum Style {
    Clock,
    Heading,
    Body,
    Strong,
    Small,
    Key,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

pub struct Canvas {
    target: ID2D1DCRenderTarget,
    writer: IDWriteFactory,
}

fn paint(c: Colour, alpha: f32) -> D2D1_COLOR_F {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    D2D1_COLOR_F { r, g, b, a: alpha }
}

fn rounded([left, top, right, bottom]: Area, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left, top, right, bottom }, radiusX: radius, radiusY: radius }
}

impl Canvas {
    fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                // Coordinates are scaled below, so Direct2D must not scale them again.
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            Ok(Self { target, writer: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? })
        }
    }

    pub fn clear(&self, c: Colour) {
        unsafe { self.target.Clear(Some(&paint(c, 1.0))) };
    }

    pub fn fill(&self, at: Area, radius: f32, c: Colour, alpha: f32) {
        unsafe {
            if let Ok(brush) = self.target.CreateSolidColorBrush(&paint(c, alpha), None) {
                self.target.FillRoundedRectangle(&rounded(at, radius), &brush);
            }
        }
    }

    pub fn outline(&self, at: Area, radius: f32, width: f32, c: Colour) {
        unsafe {
            if let Ok(brush) = self.target.CreateSolidColorBrush(&paint(c, 1.0), None) {
                self.target.DrawRoundedRectangle(&rounded(at, radius), &brush, width, None);
            }
        }
    }

    /// A left-to-right blend. Fills the area, or only outlines it when `width` is given.
    pub fn blend(&self, at: Area, radius: f32, colours: &[Colour], width: Option<f32>) {
        let stops: Vec<_> = colours
            .iter()
            .enumerate()
            .map(|(i, c)| D2D1_GRADIENT_STOP {
                position: i as f32 / (colours.len() - 1) as f32,
                color: paint(*c, 1.0),
            })
            .collect();
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: at[0], y: 0.0 },
            endPoint: D2D_POINT_2F { x: at[2], y: 0.0 },
        };
        unsafe {
            let Ok(stops) = self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let Ok(brush) = self.target.CreateLinearGradientBrush(&line, None, &stops) else { return };
            match width {
                Some(width) => self.target.DrawRoundedRectangle(&rounded(at, radius), &brush, width, None),
                None => self.target.FillRoundedRectangle(&rounded(at, radius), &brush),
            }
        }
    }

    pub fn text(&self, text: &str, [left, top, right, bottom]: Area, style: Style, align: Align, c: Colour) {
        let (size, weight) = match style {
            Style::Clock => (46.0, DWRITE_FONT_WEIGHT_NORMAL),
            Style::Heading => (25.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Style::Body => (14.0, DWRITE_FONT_WEIGHT_NORMAL),
            Style::Strong => (14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Style::Small => (13.0, DWRITE_FONT_WEIGHT_NORMAL),
            Style::Key => (10.0, DWRITE_FONT_WEIGHT_NORMAL),
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.writer.CreateTextFormat(
                FONT,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-gb"),
            );
            let (Ok(format), Ok(brush)) = (format, self.target.CreateSolidColorBrush(&paint(c, 1.0), None)) else {
                return;
            };
            let _ = format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Centre => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let area = D2D_RECT_F { left, top, right, bottom };
            self.target.DrawText(&wide, &format, &area, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
}

thread_local! {
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
}

/// Draws onto `dc`; `scale` is 1.0 at 100% display scaling.
pub fn on(dc: HDC, area: RECT, scale: f32, picture: impl FnOnce(&Canvas)) {
    CANVAS.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Canvas::new().ok();
        }
        let Some(canvas) = slot else { return };
        let drawn = unsafe {
            canvas.target.BindDC(dc, &area).and_then(|_| {
                canvas.target.BeginDraw();
                canvas.target.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
                picture(canvas);
                canvas.target.EndDraw(None, None)
            })
        };
        // The graphics driver restarted: start fresh on the next draw.
        if drawn.is_err() {
            *slot = None;
        }
    });
}
