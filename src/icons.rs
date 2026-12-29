//! Product icons taken at run time from the apps installed on this PC. None are shipped.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::backdrop::thumbnail;
use crate::gfx::Pixels;
use crate::ui::Icons;

const SIZE_PX: i32 = 96;

pub fn load() -> Icons {
    let claude_exe = || shell_icon(&crate::claude::find_exe()?.display().to_string());
    Icons {
        claude: app_icon("Claude_pzs8sxrjxfjjc", "Claude").or_else(claude_exe),
        openai: app_icon("OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0", "ChatGPT")
            .or_else(|| app_icon("OpenAI.Codex_2p2nqsd0c76g0", "App")),
        nvidia: exe_icon(r"NVIDIA Corporation\NVIDIA App\CEF\NVIDIA App.exe"),
    }
}

/// The icon inside a program file below Program Files, without the Shell.
fn exe_icon(path: &str) -> Option<Pixels> {
    let file = PathBuf::from(std::env::var_os("ProgramFiles")?).join(path);
    let mut name = [0u16; 260];
    let wide: Vec<u16> = file.as_os_str().encode_wide().collect();
    name.get_mut(..wide.len())?.copy_from_slice(&wide);
    unsafe {
        let mut icon = [HICON::default()];
        let n = PrivateExtractIconsW(&name, 0, SIZE_PX, SIZE_PX, Some(&mut icon), None, 0);
        if n == 0 || icon[0].is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let ok = GetIconInfo(icon[0], &mut info).is_ok();
        let _ = DestroyIcon(icon[0]);
        let px = pixels(info.hbmColor).filter(|_| ok);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let mut px = px?;
        for p in px.bgra.as_chunks_mut::<4>().0 {
            let a = p[3] as u16;
            p[..3]
                .iter_mut()
                .for_each(|c| *c = (*c as u16 * a / 255) as u8);
        }
        Some(px)
    }
}

/// The Shell can draw any app's icon, but keeps some 10 MB of its libraries loaded for it, so the
/// app's own image file comes first.
fn app_icon(family: &str, app: &str) -> Option<Pixels> {
    logo_file(family)
        .and_then(|f| thumbnail(&HSTRING::from(f.as_os_str()), SIZE_PX as u32).ok())
        .map(|(px, _)| px)
        .filter(|px| px.width == px.height)
        .or_else(|| shell_icon(&format!(r"shell:AppsFolder\{family}!{app}")))
}

fn logo_file(family: &str) -> Option<PathBuf> {
    let dir = package_dir(family)?;
    let manifest = std::fs::read_to_string(dir.join("AppxManifest.xml")).ok()?;
    let logo = manifest
        .split("Square44x44Logo=\"")
        .nth(1)?
        .split('"')
        .next()?;
    let stem = dir.join(logo).with_extension("");
    ["96_altform-unplated", "256_altform-unplated", "96", "256"]
        .iter()
        .map(|v| PathBuf::from(format!("{}.targetsize-{v}.png", stem.display())))
        .find(|f| f.is_file())
}

/// Install folder of a Store app, for the current user.
fn package_dir(family: &str) -> Option<PathBuf> {
    let family = HSTRING::from(family);
    unsafe {
        let (mut count, mut len) = (0, 0);
        let _ = GetPackagesByPackageFamily(&family, &mut count, None, &mut len, None);
        let (mut names, mut text) = (
            vec![PWSTR::null(); count as usize],
            vec![0u16; len as usize],
        );
        GetPackagesByPackageFamily(
            &family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(text.as_mut_ptr())),
        )
        .ok()
        .ok()?;
        let name = PCWSTR(names.first()?.0);
        let mut n = 0;
        let _ = GetPackagePathByFullName(name, &mut n, None);
        let mut path = vec![0u16; n as usize];
        GetPackagePathByFullName(name, &mut n, Some(PWSTR(path.as_mut_ptr())))
            .ok()
            .ok()?;
        Some(OsString::from_wide(path.strip_suffix(&[0])?).into())
    }
}

fn shell_icon(name: &str) -> Option<Pixels> {
    unsafe {
        let f: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(name), None).ok()?;
        let bmp = f
            .GetImage(
                SIZE {
                    cx: SIZE_PX,
                    cy: SIZE_PX,
                },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let px = pixels(bmp);
        let _ = DeleteObject(bmp.into());
        px
    }
}

unsafe fn pixels(bmp: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(
            bmp.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut b).cast()),
        ) == 0
            || b.bmWidth != b.bmHeight
        {
            return None;
        }
        let n = b.bmWidth;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: n,
                biHeight: -n,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (n * n * 4) as usize];
        let dc = GetDC(None);
        let got = GetDIBits(
            dc,
            bmp,
            0,
            n as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        // An icon with no alpha at all would draw as nothing.
        (got == n && bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0)).then_some(Pixels {
            width: n as u32,
            height: n as u32,
            bgra,
        })
    }
}
