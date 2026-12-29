//! The NVIDIA API key: kept in Windows Credential Manager, or taken from `NVIDIA_API_KEY`.
//! It is read when needed, never written to a file and never shown.

use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_NOT_FOUND, ERROR_SUCCESS, HWND};
use windows::Win32::Security::Credentials::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const TARGET: PCWSTR = w!("UsageWidget/NVIDIA API key");
const VARIABLE: &str = "NVIDIA_API_KEY";

/// Overwrite, in a way the compiler may not leave out.
fn wipe<T: Default + Copy>(data: &mut [T]) {
    for v in data {
        unsafe { std::ptr::write_volatile(v, T::default()) };
    }
}

/// Also keeps line breaks and other surprises out of the request header.
pub fn plausible(key: &str) -> bool {
    let body = key.strip_prefix("nvapi-").unwrap_or_default();
    (20..=512).contains(&body.len())
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn stored() -> Option<String> {
    unsafe {
        let mut c = std::ptr::null_mut();
        CredReadW(TARGET, CRED_TYPE_GENERIC, None, &mut c).ok()?;
        let (at, len) = ((*c).CredentialBlob, (*c).CredentialBlobSize as usize);
        let key = (!at.is_null()).then(|| {
            let blob = std::slice::from_raw_parts_mut(at, len);
            let key = String::from_utf8(blob.to_vec()).ok();
            wipe(blob);
            key
        });
        CredFree(c.cast());
        key.flatten()
    }
}

/// The variable as saved for this user. The copy a program is started with never changes, so a
/// renewed key would go unnoticed.
fn saved_variable() -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            &HSTRING::from(VARIABLE),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let end = text.iter().position(|c| *c == 0).unwrap_or(0);
    let key = String::from_utf16_lossy(&text[..end]);
    wipe(&mut text);
    (r == ERROR_SUCCESS).then_some(key)
}

/// The key saved here, or else the one other NVIDIA tools use.
pub fn key() -> Option<String> {
    let own = std::env::var(VARIABLE).ok();
    // The test scripts hand their own key to the development build.
    let variable = if cfg!(debug_assertions) {
        own
    } else {
        saved_variable().or(own)
    };
    stored()
        .or(variable)
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

pub fn store(key: &str) -> windows::core::Result<()> {
    let mut blob = key.as_bytes().to_vec();
    let c = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(TARGET.0 as _),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    let r = unsafe { CredWriteW(&c, 0) };
    wipe(&mut blob);
    r
}

pub fn forget() -> windows::core::Result<()> {
    match unsafe { CredDeleteW(TARGET, CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        r => r,
    }
}

/// A name and password the way the password dialog takes and returns them.
fn pack(password: &HSTRING) -> Option<Vec<u8>> {
    let mut data = vec![0u8; 4096];
    let mut size = data.len() as u32;
    let to = Some(data.as_mut_ptr());
    let flags = CRED_PACK_GENERIC_CREDENTIALS;
    let name = w!("NVIDIA API key");
    unsafe { CredPackAuthenticationBufferW(flags, name, password, to, &mut size) }.ok()?;
    data.truncate(size as usize);
    Some(data)
}

/// The password in what the dialog returned, which is wiped.
fn unpack(data: &mut [u8]) -> windows::core::Result<String> {
    let (mut user, mut pass) = ([0u16; 514], [0u16; 1024]);
    let (mut user_len, mut pass_len) = (user.len() as u32, pass.len() as u32);
    let read = unsafe {
        CredUnPackAuthenticationBufferW(
            CRED_PACK_FLAGS(0),
            data.as_ptr().cast(),
            data.len() as u32,
            Some(PWSTR(user.as_mut_ptr())),
            &mut user_len,
            None,
            None,
            Some(PWSTR(pass.as_mut_ptr())),
            &mut pass_len,
        )
    };
    wipe(data);
    let end = pass.iter().position(|c| *c == 0).unwrap_or(pass.len());
    let key = String::from_utf16_lossy(&pass[..end]).trim().to_string();
    wipe(&mut pass);
    read.map(|_| key)
}

/// Windows' own password dialog. `Ok(None)` when cancelled, an empty text to forget the key.
pub fn ask(owner: HWND) -> Result<Option<String>, String> {
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner,
        pszMessageText: w!(
            "Paste your key (nvapi-…) into the password field. It is kept in Windows Credential \
             Manager and sent to NVIDIA only. Leave the field empty to remove a saved key."
        ),
        pszCaptionText: w!("NVIDIA API key"),
        ..Default::default()
    };
    // Only so that the name field is filled in.
    let known = pack(&HSTRING::new()).unwrap_or_default();
    let (mut package, mut out, mut len) = (0, std::ptr::null_mut(), 0);
    let r = unsafe {
        CredUIPromptForWindowsCredentialsW(
            Some(&info),
            0,
            &mut package,
            (!known.is_empty()).then_some(known.as_ptr().cast()),
            known.len() as u32,
            &mut out,
            &mut len,
            None,
            CREDUIWIN_GENERIC,
        )
    };
    if r == ERROR_CANCELLED.0 {
        return Ok(None);
    }
    if r != 0 || out.is_null() {
        return Err(format!("Windows could not ask for the key (error {r})."));
    }
    let key = unsafe {
        let key = unpack(std::slice::from_raw_parts_mut(out.cast(), len as usize));
        CoTaskMemFree(Some(out));
        key
    }
    .map_err(|e| e.message().to_string())?;
    if !key.is_empty() && !plausible(&key) {
        return Err("That is not an NVIDIA API key. Keys start with “nvapi-”.".into());
    }
    Ok(Some(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_key_shaped_text_is_sent() {
        assert!(plausible("nvapi-abcdefghijklmnopqrst_-09"));
        for bad in [
            "",
            "nvapi-",
            "nvapi-short",
            "sk-abcdefghijklmnopqrstuvwxyz",
            "nvapi-abcdefghijklmnopqrst\r\nX-Other: 1",
            "nvapi-abcdefghijklmnop&credentials=x",
        ] {
            assert!(!plausible(bad), "{bad:?}");
        }
    }

    #[test]
    fn what_was_typed_is_read_and_wiped() {
        for typed in [
            "nvapi-typed-into-the-dialog",
            " nvapi-pasted-with-spaces-and-more ",
            "",
        ] {
            let mut data = pack(&HSTRING::from(typed)).unwrap();
            assert_eq!(unpack(&mut data).unwrap(), typed.trim());
            assert!(data.iter().all(|b| *b == 0));
        }
    }

    /// Leaves a key the user has saved alone, and touches Credential Manager only for a moment.
    #[test]
    fn a_saved_key_comes_back_and_goes() {
        if stored().is_some() {
            return;
        }
        store("nvapi-only-a-test-of-the-store").unwrap();
        let back = stored();
        forget().unwrap();
        assert_eq!(back.as_deref(), Some("nvapi-only-a-test-of-the-store"));
        assert!(stored().is_none());
        assert!(forget().is_ok(), "nothing left to forget is fine");
    }
}
