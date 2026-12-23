//! Directory change notifications through overlapped `ReadDirectoryChangesW`.

use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::core::PCWSTR;

const BUFFER: usize = 16 << 10;

pub struct Watcher {
    root: PathBuf,
    recursive: bool,
    dir: HANDLE,
    pub event: HANDLE,
    // Boxed: the kernel writes here while a request is pending, so the addresses must not move.
    overlapped: Box<OVERLAPPED>,
    buffer: Box<[u32; BUFFER / 4]>,
}

pub enum Changes {
    Files(Vec<PathBuf>),
    /// Too many changes to list; the caller must look at the tree again.
    Overflow,
    /// The folder went away.
    Lost,
}

impl Watcher {
    pub fn new(root: &Path, recursive: bool) -> Option<Self> {
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
        let (dir, event) = unsafe {
            let dir = CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
            .ok()?;
            let Ok(event) = CreateEventW(None, true, false, None) else {
                let _ = CloseHandle(dir);
                return None;
            };
            (dir, event)
        };
        let mut w = Self {
            root: root.to_owned(),
            recursive,
            dir,
            event,
            overlapped: Box::default(),
            buffer: Box::new([0; BUFFER / 4]),
        };
        w.arm().then_some(w)
    }

    fn arm(&mut self) -> bool {
        *self.overlapped = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        unsafe {
            ReadDirectoryChangesW(
                self.dir,
                self.buffer.as_mut_ptr().cast(),
                BUFFER as u32,
                self.recursive,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
                None,
                Some(&mut *self.overlapped),
                None,
            )
            .is_ok()
        }
    }

    /// Collect finished notifications and ask for the next batch. Call when `event` is signalled.
    pub fn take(&mut self) -> Changes {
        let mut bytes = 0;
        if unsafe { GetOverlappedResult(self.dir, &*self.overlapped, &mut bytes, false) }.is_err() {
            return Changes::Lost;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        let data = unsafe {
            std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), bytes as usize)
        };
        let word = |o: usize| {
            data.get(o..o + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
        };
        let mut at = 0;
        while let (Some(next), Some(len)) = (word(at), word(at + 8)) {
            if let Some(name) = data.get(at + 12..at + 12 + len) {
                let wide: Vec<u16> = name
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let path = self.root.join(std::ffi::OsString::from_wide(&wide));
                if !files.contains(&path) {
                    files.push(path);
                }
            }
            if next == 0 {
                break;
            }
            at += next;
        }
        if !self.arm() {
            return Changes::Lost;
        }
        if bytes == 0 {
            Changes::Overflow
        } else {
            Changes::Files(files)
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe {
            let mut n = 0;
            if CancelIoEx(self.dir, Some(&*self.overlapped)).is_ok() {
                // The kernel may still own the buffer until the cancelled request completes.
                let _ = GetOverlappedResult(self.dir, &*self.overlapped, &mut n, true);
            }
            let _ = CloseHandle(self.dir);
            let _ = CloseHandle(self.event);
        }
    }
}
