//! Short HTTPS requests through WinHTTP, which is part of Windows and follows its proxy settings.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Far above any answer expected here.
const MAX_BODY: usize = 4 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Option<Self> {
        (!h.is_null()).then_some(Self(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub struct Answer {
    pub status: u32,
    pub body: Vec<u8>,
    /// Seconds the server asked to wait.
    pub retry_after: Option<i64>,
}

/// Holds the connections of one read and closes them with it.
pub struct Client(Handle);

impl Client {
    pub fn new() -> Option<Self> {
        unsafe {
            let agent = HSTRING::from(concat!("UsageWidget/", env!("CARGO_PKG_VERSION")));
            let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
            let none = PCWSTR::null();
            let s = Handle::new(WinHttpOpen(&agent, access, none, none, 0))?;
            WinHttpSetTimeouts(s.0, 10_000, 10_000, 10_000, 20_000).ok()?;
            Some(Self(s))
        }
    }

    /// GET, or POST with `form` as the body. `None` means no usable answer came back.
    pub fn send(&self, url: &str, key: Option<&str>, form: Option<&str>) -> Option<Answer> {
        let (secure, rest) = match url.strip_prefix("https://") {
            Some(r) => (true, r),
            // Only the test script's stand-in on this PC is reached without encryption.
            None => (false, url.strip_prefix("http://127.0.0.1:")?),
        };
        if !secure && !cfg!(debug_assertions) {
            return None;
        }
        let (host, path) = rest.split_once('/')?;
        let (host, port) = if secure {
            (host, 443)
        } else {
            ("127.0.0.1", host.parse().ok()?)
        };
        unsafe {
            let c = Handle::new(WinHttpConnect(self.0.0, &HSTRING::from(host), port, 0))?;
            let r = Handle::new(WinHttpOpenRequest(
                c.0,
                if form.is_some() {
                    w!("POST")
                } else {
                    w!("GET")
                },
                &HSTRING::from(format!("/{path}")),
                PCWSTR::null(),
                PCWSTR::null(),
                null_mut(),
                if secure {
                    WINHTTP_FLAG_SECURE
                } else {
                    WINHTTP_OPEN_REQUEST_FLAGS(0)
                },
            ))?;
            // A redirect could carry the key to another server. None of these addresses needs one.
            let off = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            let option = WINHTTP_OPTION_DISABLE_FEATURE;
            WinHttpSetOption(Some(r.0), option, Some(&off.to_ne_bytes())).ok()?;

            let mut headers = "Accept: application/json\r\n".to_string();
            if form.is_some() {
                headers += "Content-Type: application/x-www-form-urlencoded\r\n";
            }
            if let Some(k) = key {
                headers += &format!("Authorization: Bearer {k}\r\n");
            }
            let headers: Vec<u16> = headers.encode_utf16().collect();
            let body = form.unwrap_or_default().as_bytes();
            let n = body.len() as u32;
            let data = (n > 0).then_some(body.as_ptr().cast());
            WinHttpSendRequest(r.0, Some(&headers), data, n, n, 0).ok()?;
            WinHttpReceiveResponse(r.0, null_mut()).ok()?;

            let number = |what: u32| {
                let mut text = [0u16; 32];
                let mut size = size_of_val(&text) as u32;
                let to = Some(text.as_mut_ptr().cast());
                WinHttpQueryHeaders(r.0, what, PCWSTR::null(), to, &mut size, null_mut()).ok()?;
                let text = String::from_utf16_lossy(&text[..size as usize / 2]);
                text.trim().parse::<u32>().ok()
            };
            let status = number(WINHTTP_QUERY_STATUS_CODE)?;
            // Given as a date instead, the usual growing pause has to do.
            let retry_after = number(WINHTTP_QUERY_RETRY_AFTER).map(i64::from);
            let mut body = vec![];
            let mut part = vec![0u8; 16 << 10];
            loop {
                let mut got = 0;
                WinHttpReadData(r.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got).ok()?;
                if got == 0 {
                    break;
                }
                body.extend_from_slice(&part[..got as usize]);
                if body.len() > MAX_BODY {
                    return None;
                }
            }
            Some(Answer {
                status,
                body,
                retry_after,
            })
        }
    }
}
