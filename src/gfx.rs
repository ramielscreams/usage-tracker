//! Drawing: Direct2D and DirectWrite, in software, into a per-pixel-alpha layered window.

use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::*;

static INTER: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");
const FAMILY: PCWSTR = w!("Inter Variable Text");

/// Room around the card for its shadow, in DIPs.
pub const MARGIN: f32 = 12.0;
pub const RADIUS: f32 = 24.0;

pub type Rgba = D2D1_COLOR_F;
pub const fn rgba(hex: u32, a: f32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 255) as f32 / 255.0,
        g: ((hex >> 8) & 255) as f32 / 255.0,
        b: (hex & 255) as f32 / 255.0,
        a,
    }
}

/// Factories and the font: shared by the window and by off-screen rendering.
#[derive(Clone)]
pub struct Kit {
    pub d2d: ID2D1Factory,
    dwrite: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    typography: IDWriteTypography,
}

impl Kit {
    pub fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = dwrite.CreateInMemoryFontFileLoader()?;
            dwrite.RegisterFontFileLoader(&loader)?;
            // Passing an owner object tells DirectWrite the bytes outlive the font, so it does not copy them.
            let file = loader.CreateInMemoryFontFileReference(
                &dwrite,
                INTER.as_ptr().cast(),
                INTER.len() as u32,
                &d2d,
            )?;
            let builder = dwrite.CreateFontSetBuilder()?;
            builder.AddFontFile(&file)?;
            let fonts = dwrite.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            let typography = dwrite.CreateTypography()?;
            // Fixed-width digits: a changing number never moves its neighbours.
            typography.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Self {
                d2d,
                dwrite,
                fonts,
                typography,
            })
        }
    }

    /// Apple's continuous corner: curvature eases in over about 1.53 radii instead of starting at once.
    pub fn card(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<ID2D1PathGeometry> {
        // One corner as (along the incoming edge, along the outgoing edge), in radii from the corner.
        const C: [(f32, f32); 10] = [
            (1.52866, 0.0),
            (1.08849, 0.0),
            (0.86841, 0.0),
            (0.63149, 0.07491),
            (0.37282, 0.16906),
            (0.16906, 0.37282),
            (0.07491, 0.63149),
            (0.0, 0.86841),
            (0.0, 1.08849),
            (0.0, 1.52866),
        ];
        let r = r.min(w.min(h) / 2.0 / 1.52866);
        let (x2, y2) = (x + w, y + h);
        // For each corner: map (incoming, outgoing) distances to a point, clockwise from top right.
        let map: [&dyn Fn(f32, f32) -> Vector2; 4] = [
            &|a, b| Vector2 {
                x: x2 - a * r,
                y: y + b * r,
            },
            &|a, b| Vector2 {
                x: x2 - b * r,
                y: y2 - a * r,
            },
            &|a, b| Vector2 {
                x: x + a * r,
                y: y2 - b * r,
            },
            &|a, b| Vector2 {
                x: x + b * r,
                y: y + a * r,
            },
        ];
        unsafe {
            let g = self.d2d.CreatePathGeometry()?.cast::<ID2D1PathGeometry>()?;
            let s = g.Open()?;
            s.BeginFigure(map[0](C[0].0, C[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for m in map {
                let p = C.map(|(a, b)| m(a, b));
                s.AddLine(p[0]);
                for i in [1, 4, 7] {
                    s.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: p[i],
                        point2: p[i + 1],
                        point3: p[i + 2],
                    });
                }
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            Ok(g)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct Font {
    pub size: f32,
    pub weight: i32,
}

/// Draws in DIPs relative to the card's top-left corner.
pub struct Canvas<'a> {
    pub kit: &'a Kit,
    pub dc: &'a ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    scale: f32,
}

impl<'a> Canvas<'a> {
    pub fn new(
        kit: &'a Kit,
        dc: &'a ID2D1RenderTarget,
        scale: f32,
        origin: (f32, f32),
    ) -> Result<Self> {
        unsafe {
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(&Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: origin.0,
                m32: origin.1,
            });
            Ok(Self {
                scale,
                kit,
                dc,
                brush: dc.CreateSolidColorBrush(&rgba(0, 1.0), None)?,
            })
        }
    }

    fn paint(&self, c: Rgba) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    fn layout(&self, s: &str, f: Font, align: Align, w: f32) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let fmt = self.kit.dwrite.CreateTextFormat(
                FAMILY,
                &self.kit.fonts,
                DWRITE_FONT_WEIGHT(f.weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                f.size,
                w!("en-us"),
            )?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            fmt.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            // Baseline sits exactly `size` below the origin, so callers can align by baseline.
            fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, f.size * 1.3, f.size)?;
            let sign = self.kit.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            fmt.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &sign,
            )?;
            let l = self
                .kit
                .dwrite
                .CreateTextLayout(&text, &fmt, w, f.size * 1.3)?;
            // Digits only: the feature would also widen the hyphen in "GPT-5.6".
            for (i, _) in text
                .iter()
                .enumerate()
                .filter(|(_, c)| (48..58).contains(*c))
            {
                l.SetTypography(
                    &self.kit.typography,
                    DWRITE_TEXT_RANGE {
                        startPosition: i as u32,
                        length: 1,
                    },
                )?;
            }
            Ok(l)
        }
    }

    /// Text on `baseline`, within `x..x + w`. Overlong text ends in an ellipsis.
    pub fn text(&self, s: &str, x: f32, baseline: f32, w: f32, f: Font, c: Rgba, align: Align) {
        if let Ok(l) = self.layout(s, f, align, w) {
            unsafe {
                self.dc.DrawTextLayout(
                    Vector2 {
                        x,
                        y: baseline - f.size,
                    },
                    &l,
                    self.paint(c),
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
    }

    pub fn width(&self, s: &str, f: Font) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.layout(s, f, Align::Left, 4096.0) {
            Ok(l) if unsafe { l.GetMetrics(&mut m) }.is_ok() => m.widthIncludingTrailingWhitespace,
            _ => 0.0,
        }
    }

    pub fn pill(&self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            self.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: h / 2.0,
                    radiusY: h / 2.0,
                },
                self.paint(c),
            )
        };
    }

    /// A rectangle with evenly rounded corners, filled or as an outline of width `line`.
    pub fn round(&self, r: D2D_RECT_F, radius: f32, c: Rgba, line: Option<f32>) {
        let i = line.unwrap_or(0.0) / 2.0;
        let shape = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.left + i,
                top: r.top + i,
                right: r.right - i,
                bottom: r.bottom - i,
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            match line {
                Some(w) => self.dc.DrawRoundedRectangle(&shape, self.paint(c), w, None),
                None => self.dc.FillRoundedRectangle(&shape, self.paint(c)),
            }
        }
    }

    /// Connected line segments with round ends.
    pub fn lines(&self, points: &[(f32, f32)], width: f32, c: Rgba) {
        for p in points.windows(2) {
            let [a, b] = [p[0], p[1]].map(|(x, y)| Vector2 { x, y });
            unsafe { self.dc.DrawLine(a, b, self.paint(c), width, None) };
        }
        for &(x, y) in points {
            self.pill(x - width / 2.0, y - width / 2.0, width, width, c);
        }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        unsafe {
            self.dc.FillRectangle(
                &D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
                self.paint(c),
            )
        };
    }

    /// Clockwise arc from 12 o'clock covering `frac` of the circle, with round ends.
    pub fn arc(&self, cx: f32, cy: f32, r: f32, width: f32, frac: f32, c: Rgba) {
        let brush = self.paint(c);
        unsafe {
            if frac >= 0.9995 {
                let e = D2D1_ELLIPSE {
                    point: Vector2 { x: cx, y: cy },
                    radiusX: r,
                    radiusY: r,
                };
                self.dc.DrawEllipse(&e, brush, width, None);
                return;
            }
            let draw = || -> Result<()> {
                let g = self.kit.d2d.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(Vector2 { x: cx, y: cy - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                let (sin, cos) = (frac * std::f32::consts::TAU).sin_cos();
                s.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 {
                        x: cx + r * sin,
                        y: cy - r * cos,
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if frac > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                let round = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                };
                let style = self
                    .kit
                    .d2d
                    .cast::<ID2D1Factory>()?
                    .CreateStrokeStyle(&round, None)?;
                self.dc.DrawGeometry(&g, brush, width, &style);
                Ok(())
            };
            let _ = draw();
        }
    }

    /// Soft ambient shadow outside the card and a light edge inside it.
    pub fn card_edge(&self, w: f32, h: f32, radius: f32, shadow: f32, light: f32) {
        let line = 1.0;
        const STEPS: i32 = 11;
        for i in 0..STEPS {
            let d = i as f32 + 0.5;
            let falloff = 1.0 - d / STEPS as f32;
            if let Ok(g) = self
                .kit
                .card(-d, -d + 1.0, w + 2.0 * d, h + 2.0 * d - 1.0, radius + d)
            {
                unsafe {
                    self.dc.DrawGeometry(
                        &g,
                        self.paint(rgba(0, shadow * falloff * falloff)),
                        1.2,
                        None,
                    )
                };
            }
        }
        let edge = || -> Result<()> {
            unsafe {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xFFFFFF, light),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.35,
                        color: rgba(0xFFFFFF, light * 0.35),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(0xFFFFFF, light * 0.55),
                    },
                ];
                let stops = self.dc.CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                let b = self.dc.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2 { x: 0.0, y: 0.0 },
                        endPoint: Vector2 { x: 0.0, y: h },
                    },
                    None,
                    &stops,
                )?;
                let i = line / 2.0;
                self.dc.DrawGeometry(
                    &self.kit.card(i, i, w - line, h - line, radius - i)?,
                    &b,
                    line,
                    None,
                );
            }
            Ok(())
        };
        let _ = edge();
    }

    fn bitmap(&self, px: &Pixels) -> Result<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: px.width,
            height: px.height,
        };
        unsafe {
            self.dc
                .CreateBitmap(size, Some(px.bgra.as_ptr().cast()), px.width * 4, &props)
        }
    }

    pub fn image(&self, px: &Pixels, x: f32, y: f32, size: f32) {
        // Linear scaling blends two pixels at most, so get within twice the drawn size first.
        let mut half = None;
        while half.as_ref().unwrap_or(px).width as f32 >= 2.0 * size * self.scale {
            half = Some(half.as_ref().unwrap_or(px).halved());
        }
        if let Ok(b) = self.bitmap(half.as_ref().unwrap_or(px)) {
            let to = D2D_RECT_F {
                left: x,
                top: y,
                right: x + size,
                bottom: y + size,
            };
            unsafe {
                self.dc.DrawBitmap(
                    &b,
                    Some(&to),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            };
        }
    }

    /// Fill the card: blurred wallpaper under `tint`, or `tint` alone. `area` is where the whole
    /// wallpaper lies, in DIPs relative to the card.
    pub fn card(&self, w: f32, h: f32, tint: Rgba, wallpaper: Option<(&Pixels, D2D_RECT_F)>) {
        let fill = || -> Result<()> {
            let shape = self.kit.card(0.0, 0.0, w, h, RADIUS)?;
            unsafe {
                if let Some((px, area)) = wallpaper {
                    let to = Matrix3x2 {
                        m11: (area.right - area.left) / px.width as f32,
                        m12: 0.0,
                        m21: 0.0,
                        m22: (area.bottom - area.top) / px.height as f32,
                        m31: area.left,
                        m32: area.top,
                    };
                    let edge = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    let place = D2D1_BRUSH_PROPERTIES {
                        opacity: 1.0,
                        transform: to,
                    };
                    let b =
                        self.dc
                            .CreateBitmapBrush(&self.bitmap(px)?, Some(&edge), Some(&place))?;
                    self.dc.FillGeometry(&shape, &b, None);
                }
                self.dc.FillGeometry(&shape, self.paint(tint), None);
            }
            Ok(())
        };
        let _ = fill();
    }
}

/// Premultiplied BGRA image.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Pixels {
    fn halved(&self) -> Pixels {
        let (w, h) = (self.width as usize / 2, self.height as usize / 2);
        let row = self.width as usize * 4;
        let mut bgra = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let at = 2 * y * row + 8 * x;
                for c in at..at + 4 {
                    let sum: u32 = [c, c + 4, c + row, c + row + 4]
                        .iter()
                        .map(|i| self.bgra[*i] as u32)
                        .sum();
                    bgra.push((sum / 4) as u8);
                }
            }
        }
        Pixels {
            width: w as u32,
            height: h as u32,
            bgra,
        }
    }

    /// Without the empty margin that all sides have in common, so that icons come out equally large.
    pub fn trimmed(self) -> Pixels {
        let (w, h) = (self.width as usize, self.height as usize);
        let margin = (0..w * h)
            .filter(|i| self.bgra[i * 4 + 3] >= 16)
            .map(|i| (i % w).min(i / w).min(w - 1 - i % w).min(h - 1 - i / w))
            .min()
            .unwrap_or(0);
        let rows = self.bgra.chunks_exact(w * 4).skip(margin);
        Pixels {
            width: (w - 2 * margin) as u32,
            height: (h - 2 * margin) as u32,
            bgra: rows
                .take(h - 2 * margin)
                .flat_map(|r| &r[margin * 4..(w - margin) * 4])
                .copied()
                .collect(),
        }
    }

    /// A single-colour glyph, which may be drawn in the text colour. Full-colour icons may not.
    pub fn is_glyph(&self) -> bool {
        let clear = self
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 0)
            .count();
        clear * 4 > self.bgra.len() / 4
            && self
                .bgra
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0].abs_diff(p[1]).max(p[1].abs_diff(p[2])) < 12)
    }

    pub fn recolored(&self, c: Rgba) -> Pixels {
        let ink = [c.b, c.g, c.r, 1.0];
        let bgra = self
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| ink.map(|i| (p[3] as f32 * i) as u8))
            .collect();
        Pixels {
            width: self.width,
            height: self.height,
            bgra,
        }
    }
}

/// Shows frames in a layered window. Everything is drawn in software: a GPU device costs 30 MB
/// and more in driver memory, for a picture that changes about once a minute.
pub struct Surface {
    pub kit: Kit,
    dc: HDC,
    /// The placeholder bitmap `dc` starts with; ours cannot be freed while selected.
    empty: HGDIOBJ,
    bitmap: Option<(HBITMAP, (i32, i32))>,
    target: Option<ID2D1RenderTarget>,
}

impl Surface {
    pub fn new() -> Result<Self> {
        Ok(Self::with(Kit::new()?))
    }

    /// For another window, with the factories and the font of the first.
    pub fn with(kit: Kit) -> Self {
        let dc = unsafe { CreateCompatibleDC(None) };
        Self {
            kit,
            dc,
            empty: unsafe { GetCurrentObject(dc, OBJ_BITMAP) },
            bitmap: None,
            target: None,
        }
    }

    /// Bytes stay allocated between frames only while a transition runs; see `release`.
    fn prepare(&mut self, size: (i32, i32)) -> Result<ID2D1RenderTarget> {
        if let (Some((_, s)), Some(t)) = (&self.bitmap, &self.target)
            && *s == size
        {
            return Ok(t.clone());
        }
        self.release();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0,
                biHeight: -size.1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.dc, bmp.into());
            self.bitmap = Some((bmp, size));
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let t = self.kit.d2d.CreateDCRenderTarget(&props)?;
            t.BindDC(
                self.dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: size.0,
                    bottom: size.1,
                },
            )?;
            let t: ID2D1RenderTarget = t.cast()?;
            self.target = Some(t.clone());
            Ok(t)
        }
    }

    /// Draw one frame of a `w` x `h` DIP card and show it. The window keeps its position.
    pub fn draw(
        &mut self,
        hwnd: HWND,
        w: f32,
        h: f32,
        scale: f32,
        paint: impl FnOnce(&Canvas),
    ) -> Result<()> {
        let size = (
            ((w + 2.0 * MARGIN) * scale).round() as i32,
            ((h + 2.0 * MARGIN) * scale).round() as i32,
        );
        let m = (MARGIN * scale).round();
        let dc = self.prepare(size)?;
        unsafe {
            dc.BeginDraw();
            dc.Clear(Some(&rgba(0, 0.0)));
            let painted = Canvas::new(&self.kit, &dc, scale, (m, m)).map(|c| paint(&c));
            let ended = dc.EndDraw(None, None);
            if ended.is_err() {
                self.release();
            }
            painted.and(ended)?;
            let blend = BLENDFUNCTION {
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                None,
                Some(&SIZE {
                    cx: size.0,
                    cy: size.1,
                }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    /// Free the frame buffer. Windows keeps its own copy of what is on screen.
    pub fn release(&mut self) {
        self.target = None;
        if let Some((b, _)) = self.bitmap.take() {
            unsafe {
                SelectObject(self.dc, self.empty);
                let _ = DeleteObject(b.into());
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.release();
        let _ = unsafe { DeleteDC(self.dc) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_margin_common_to_all_sides_is_trimmed() {
        let image = |n: usize, solid: &[(usize, usize)]| {
            let mut bgra = vec![0; n * n * 4];
            solid
                .iter()
                .for_each(|(x, y)| bgra[(y * n + x) * 4 + 3] = 255);
            Pixels {
                width: n as u32,
                height: n as u32,
                bgra,
            }
        };
        let p = image(7, &[(1, 3), (4, 2)]).trimmed();
        assert_eq!((p.width, p.height, p.bgra.len()), (5, 5, 100));
        assert_eq!(p.bgra[(2 * 5) * 4 + 3], 255, "(1, 3) is now (0, 2)");
        assert_eq!(image(7, &[]).trimmed().width, 7, "nothing to go by");
        assert_eq!(image(7, &[(0, 3)]).trimmed().width, 7);
    }
}
