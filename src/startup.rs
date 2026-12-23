//! "Launch at startup" through the per-user Run key.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("UsageWidget");

pub fn enabled() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    }
}

pub fn set(on: bool) -> Result<()> {
    unsafe {
        let r = if on {
            let v = HSTRING::from(format!("\"{}\"", crate::exe_path()));
            let bytes = (v.len() as u32 + 1) * 2;
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ.0,
                Some(v.as_ptr().cast()),
                bytes,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME)
        };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(Error::from_hresult(r.to_hresult()))
        }
    }
}
