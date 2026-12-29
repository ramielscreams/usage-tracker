//! Product icons taken at run time from the apps installed on this PC. None are shipped.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::backdrop::thumbnail;
use crate::gfx::Pixels;
use crate::ui::Icons;

const SIZE_PX: i32 = 96;
const CODEX_APP: &str = "OpenAI.Codex_2p2nqsd0c76g0";

pub fn load() -> Icons {
    let claude_exe = || shell_icon(&crate::claude::find_exe()?.display().to_string());
    Icons {
        claude: app_icon("Claude_pzs8sxrjxfjjc", "Claude").or_else(claude_exe),
        openai: app_icon("OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0", "ChatGPT")
            .or_else(|| app_icon(CODEX_APP, "App")),
        codex: codex_logo(),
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

/// The Codex app carries ChatGPT's icon on the outside, and the Codex logo among its packed files.
/// A copy is kept, so that the archive is searched once and an update of the app cannot take it away.
fn codex_logo() -> Option<Pixels> {
    let copy = crate::settings::data_dir().join("codex.png");
    if !copy.is_file() {
        let archive = package_dir(CODEX_APP)?.join(r"app\resources\webview.asar");
        let png = packed_file(&mut File::open(archive).ok()?, "codex-app-ga-logo")?;
        let _ = std::fs::create_dir_all(crate::settings::data_dir());
        crate::settings::write_atomic(&copy, &png).ok()?;
    }
    let (px, _) = thumbnail(&HSTRING::from(copy.as_os_str()), SIZE_PX as u32).ok()?;
    Some(px)
        .filter(|px| px.width == px.height)
        .map(Pixels::trimmed)
}

/// A PNG from an Electron archive: four numbers, a JSON index of `"name":{"size":1,"offset":"2"}`,
/// then the files. Only the one entry is read, as the whole index holds many thousands.
fn packed_file(f: &mut (impl Read + Seek), stem: &str) -> Option<Vec<u8>> {
    let mut head = [0u8; 16];
    f.read_exact(&mut head).ok()?;
    let number = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()) as u64;
    let (start, len) = (8 + number(4), number(12));
    let mut index = vec![];
    f.take(len.min(32 << 20)).read_to_end(&mut index).ok()?;
    let index = String::from_utf8(index).ok()?;
    let entry = &index[index.find(&format!("\"{stem}."))?..];
    let entry = &entry[entry.find('{')?..];
    let entry = serde_json::Deserializer::from_str(entry)
        .into_iter::<serde_json::Value>()
        .next()?
        .ok()?;
    let size = entry["size"].as_u64().filter(|s| *s <= 1 << 20)?;
    let offset: u64 = entry["offset"].as_str()?.parse().ok()?;
    f.seek(SeekFrom::Start(start.checked_add(offset)?)).ok()?;
    let mut file = vec![0; size as usize];
    f.read_exact(&mut file).ok()?;
    file.starts_with(b"\x89PNG").then_some(file)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_found_in_the_archive() {
        let pack = |index: &str, files: &[u8]| {
            let n = index.len() as u32;
            let mut a: Vec<u8> = [4, n + 8, n + 4, n]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            a.extend(index.as_bytes());
            a.extend(files);
            std::io::Cursor::new(a)
        };
        let index = r#"{"files":{"a.png":{"size":2,"offset":"0"},"logo.12ab.png":{"size":6,"offset":"2","integrity":{"blocks":["x"]}}}}"#;
        let mut a = pack(index, b"xx\x89PNG12");
        assert_eq!(packed_file(&mut a, "logo").unwrap(), b"\x89PNG12");
        assert!(packed_file(&mut pack(index, b"xx\x89PNG12"), "gone").is_none());
        assert!(packed_file(&mut pack(index, b"xxNOTPNG"), "logo").is_none());
        assert!(
            packed_file(&mut pack(index, b"xx"), "logo").is_none(),
            "cut off"
        );
        assert!(packed_file(&mut std::io::Cursor::new(vec![0xFF; 40]), "logo").is_none());
    }
}
