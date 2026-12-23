//! The card's background material: the wallpaper behind the widget, heavily blurred.
//!
//! This is what Windows' own Mica does. The live blur Windows offers to applications can be
//! withheld by the compositor without any API reporting it, which leaves a black card. Here a
//! thumbnail is blurred once per wallpaper, so an unchanged desktop costs nothing.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::gfx::Pixels;

/// Thumbnail width. The blur removes finer detail than this anyway.
const WIDTH: u32 = 96;
const BLUR: usize = 3;

/// Blurred wallpaper of one monitor.
pub struct Backdrop {
    pub image: Pixels,
    /// Screen pixels the thumbnail covers.
    pub area: RECT,
    monitor: RECT,
}

impl Backdrop {
    /// Whether this still describes the wallpaper under `at`.
    pub fn covers(&self, at: POINT) -> bool {
        let m = &self.monitor;
        (m.left..m.right).contains(&at.x) && (m.top..m.bottom).contains(&at.y)
    }

    /// `None` for tiled or unreadable wallpapers, which fall back to the opaque card.
    pub fn load(at: POINT) -> Option<Self> {
        unsafe {
            let w: IDesktopWallpaper =
                CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
            let home = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            let (id, monitor) = (0..w.GetMonitorDevicePathCount().ok()?).find_map(|i| {
                let id = w.GetMonitorDevicePathAt(i).ok()?;
                if let Ok(r) = w.GetMonitorRECT(PCWSTR(id.0)) {
                    let centre = POINT {
                        x: (r.left + r.right) / 2,
                        y: (r.top + r.bottom) / 2,
                    };
                    if MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST) == home {
                        return Some((id, r));
                    }
                }
                CoTaskMemFree(Some(id.0.cast()));
                None
            })?;
            let path = w.GetWallpaper(PCWSTR(id.0));
            CoTaskMemFree(Some(id.0.cast()));
            let path = path.ok()?;
            let mut name = path.to_hstring();
            CoTaskMemFree(Some(path.0.cast()));
            // Lets tools/shots.ps1 show the material without touching the real wallpaper.
            if cfg!(debug_assertions)
                && let Some(p) = std::env::var_os("USAGE_WIDGET_WALLPAPER")
            {
                name = HSTRING::from(p.as_os_str());
            }

            let (mw, mh) = (
                (monitor.right - monitor.left) as f32,
                (monitor.bottom - monitor.top) as f32,
            );
            let color = w
                .GetBackgroundColor()
                .map(|c| c.0)
                .unwrap_or(0)
                .to_le_bytes();
            if name.is_empty() {
                let bgra = [color[2], color[1], color[0], 255].repeat(4);
                return Some(Self {
                    image: Pixels {
                        width: 2,
                        height: 2,
                        bgra,
                    },
                    area: monitor,
                    monitor,
                });
            }
            let (mut image, (iw, ih)) = thumbnail(&name, WIDTH).ok()?;
            let scale = match w.GetPosition().ok()? {
                DWPOS_STRETCH => (mw / iw, mh / ih),
                DWPOS_FILL => [(mw / iw).max(mh / ih); 2].into(),
                DWPOS_FIT => [(mw / iw).min(mh / ih); 2].into(),
                DWPOS_CENTER => (1.0, 1.0),
                _ => return None,
            };
            blur(&mut image);
            let (w, h) = (iw * scale.0, ih * scale.1);
            let (x, y) = (
                monitor.left as f32 + (mw - w) / 2.0,
                monitor.top as f32 + (mh - h) / 2.0,
            );
            let area = RECT {
                left: x as i32,
                top: y as i32,
                right: (x + w) as i32,
                bottom: (y + h) as i32,
            };
            Some(Self {
                image,
                area,
                monitor,
            })
        }
    }
}

/// Decode straight to thumbnail size. Returns it with the original dimensions.
/// An image file scaled to a width, with its original size.
pub fn thumbnail(path: &HSTRING, width: u32) -> Result<(Pixels, (f32, f32))> {
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = f.CreateDecoderFromFilename(
            path,
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih)?;
        let height = (width * ih / iw.max(1)).clamp(8, 4 * width);
        let scaler = f.CreateBitmapScaler()?;
        scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
        let conv = f.CreateFormatConverter()?;
        conv.Initialize(
            &scaler.cast::<IWICBitmapSource>()?,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        conv.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
        Ok((
            Pixels {
                width,
                height,
                bgra,
            },
            (iw as f32, ih as f32),
        ))
    }
}

/// Three box passes approximate a Gaussian. A little extra saturation keeps colour through the tint.
fn blur(p: &mut Pixels) {
    let (w, h) = (p.width as usize, p.height as usize);
    for _ in 0..3 {
        for (count, len, step, stride) in [(h, w, 4, w * 4), (w, h, w * 4, 4)] {
            let mut line = vec![0u32; len];
            for i in 0..count {
                for ch in 0..3 {
                    let at = |j: usize| i * stride + j * step + ch;
                    for (j, l) in line.iter_mut().enumerate() {
                        *l = p.bgra[at(j)] as u32;
                    }
                    for j in 0..len {
                        let sum: u32 = (0..=2 * BLUR)
                            .map(|k| line[(j + k).saturating_sub(BLUR).min(len - 1)])
                            .sum();
                        p.bgra[at(j)] = (sum / (2 * BLUR as u32 + 1)) as u8;
                    }
                }
            }
        }
    }
    for px in p.bgra.as_chunks_mut::<4>().0 {
        let grey = 0.11 * px[0] as f32 + 0.59 * px[1] as f32 + 0.30 * px[2] as f32;
        for c in &mut px[..3] {
            *c = (grey + (*c as f32 - grey) * 1.5).clamp(0.0, 255.0) as u8;
        }
        px[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_flat_colour_and_smooths_edges() {
        let mut flat = Pixels {
            width: 20,
            height: 10,
            bgra: [80, 80, 80, 255].repeat(200),
        };
        blur(&mut flat);
        assert!(flat.bgra.chunks(4).all(|p| p == [80, 80, 80, 255]));
        let mut edge = Pixels {
            width: 20,
            height: 1,
            bgra: (0..20)
                .flat_map(|x| [if x < 10 { 0 } else { 255 }; 4])
                .collect(),
        };
        blur(&mut edge);
        let v: Vec<u8> = edge.bgra.chunks(4).map(|p| p[0]).collect();
        assert!(v.windows(2).all(|w| w[0] <= w[1]), "monotonic: {v:?}");
        assert!(v[9] > 60 && v[10] < 200);
    }
}
