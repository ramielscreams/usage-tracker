//! Optional, reversible Claude Code status line integration.
//!
//! Installing sets `statusLine.command` in Claude Code's `settings.json` to a command that hands
//! the status line JSON to this program, then runs the previous command, if any, with the same
//! input. The previous value is kept so that removing the integration restores it exactly.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA,
};

use crate::settings::{data_dir, write_atomic};

const FLAG: &str = "--statusline";
/// Tags the WM_COPYDATA payload.
pub const COPYDATA_ID: usize = 0x5557_534C;

pub fn settings_path() -> PathBuf {
    crate::claude::config_dir().join("settings.json")
}
fn backup_path() -> PathBuf {
    data_dir().join("claude-statusline-backup.json")
}

/// Claude Code's own lock on its settings: a folder beside the file, for the short time of a change.
pub struct Lock(Option<PathBuf>);

impl Lock {
    pub fn take(settings: &Path) -> Lock {
        if let Some(d) = settings.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let dir = settings.with_extension("json.lock");
        for _ in 0..20 {
            match std::fs::create_dir(&dir) {
                Ok(()) => return Lock(Some(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(_) => break,
            }
        }
        // Left behind by a crash. Claude Code goes on after a while too.
        Lock(None)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(d) = &self.0 {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// The settings, and the bytes they were read from.
pub fn read_settings(path: &Path) -> Result<(Map<String, Value>, Vec<u8>), String> {
    match std::fs::read(path) {
        Ok(b) => match serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)) {
            Ok(Value::Object(o)) => Ok((o, b)),
            _ => Err(format!(
                "{} is not valid JSON, so it was left unchanged.",
                path.display()
            )),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("Could not read {}: {e}", path.display())),
    }
}

pub fn write_settings(path: &Path, s: &Map<String, Value>, read: &[u8]) -> Result<(), String> {
    // Write through a symbolic link instead of replacing it, for settings kept in a dotfiles folder.
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut b = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    b.push(b'\n');
    if std::fs::read(path).unwrap_or_default() != read {
        return Err("Claude Code's settings changed at the same moment. Please try again.".into());
    }
    write_atomic(path, &b).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

fn is_ours(status_line: Option<&Value>) -> bool {
    status_line
        .and_then(|s| s["command"].as_str())
        .is_some_and(|c| c.contains(FLAG) && c.contains("usage-widget"))
}

pub fn installed() -> bool {
    read_settings(&settings_path()).is_ok_and(|(s, _)| is_ours(s.get("statusLine")))
}

/// Shell command that feeds the widget first and then behaves exactly like `previous`.
fn wrap(exe: &str, previous: Option<&str>, bash: bool) -> Option<String> {
    let exe = exe.replace('\\', "/");
    Some(match (previous, bash) {
        (None, true) => format!("'{}' {FLAG}", exe.replace('\'', r"'\''")),
        (Some(p), true) => format!(
            // The added "x" keeps $(...) from dropping trailing newlines.
            "usage_in=$(cat; printf x); usage_in=${{usage_in%x}}; printf '%s' \"$usage_in\" | '{}' {FLAG}; printf '%s' \"$usage_in\" | {{ {p}\n}}",
            exe.replace('\'', r"'\''")
        ),
        (None, false) => format!("$input | & '{}' {FLAG}", exe.replace('\'', "''")),
        // PowerShell consumes its input while reading it, so a second reader cannot be given the
        // same bytes. Leave such a setup alone.
        (Some(_), false) => return None,
    })
}

/// Claude Code runs status lines in Git Bash when it is installed, otherwise in PowerShell.
fn uses_bash() -> bool {
    std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").is_some()
        || crate::find_in_path("git.exe").is_some()
        || Path::new(r"C:\Program Files\Git\bin\bash.exe").is_file()
}

pub fn install() -> Result<(), String> {
    install_at(
        &settings_path(),
        &backup_path(),
        &crate::exe_path(),
        uses_bash(),
    )
}

fn install_at(path: &Path, backup: &Path, exe: &str, bash: bool) -> Result<(), String> {
    let _lock = Lock::take(path);
    let (mut s, read) = read_settings(path)?;
    let current = s.get("statusLine").cloned();
    if is_ours(current.as_ref()) {
        return Ok(());
    }
    let mut line =
        match &current {
            Some(Value::Object(o)) => o.clone(),
            None | Some(Value::Null) => Map::new(),
            Some(_) => return Err(
                "The existing status line setting has an unknown format, so it was left unchanged."
                    .into(),
            ),
        };
    let previous = line.get("command").and_then(Value::as_str);
    if current.as_ref().is_some_and(|c| !c.is_null()) && previous.is_none() {
        return Err("The existing status line is not a command, so it was left unchanged.".into());
    }
    let command = wrap(exe, previous, bash)
        .ok_or("Keeping your current status line alongside this feed needs Git for Windows. Nothing was changed.")?;
    line.insert("type".into(), json!("command"));
    line.insert("command".into(), json!(command));
    if let Some(d) = backup.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // The backup must exist before anything is changed.
    let b = json!({"settings": path, "installed_command": command, "previous": current});
    write_atomic(backup, b.to_string().as_bytes())
        .map_err(|e| format!("Could not save a backup: {e}"))?;
    s.insert("statusLine".into(), Value::Object(line));
    write_settings(path, &s, &read)
}

pub fn uninstall() -> Result<(), String> {
    // The file that was changed, even if CLAUDE_CONFIG_DIR differs today.
    let changed = std::fs::read(backup_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|b| b["settings"].as_str().map(PathBuf::from));
    uninstall_at(&changed.unwrap_or_else(settings_path), &backup_path())
}

fn uninstall_at(path: &Path, backup: &Path) -> Result<(), String> {
    let _lock = Lock::take(path);
    let (mut s, read) = read_settings(path)?;
    if !is_ours(s.get("statusLine")) {
        // Removed or replaced by the user since; their choice stands.
        let _ = std::fs::remove_file(backup);
        return Ok(());
    }
    let b: Value = std::fs::read(backup)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("The backup of your previous status line is missing. Edit statusLine in Claude Code's settings.json by hand.")?;
    if b["installed_command"] != s["statusLine"]["command"] {
        return Err("The status line command was edited after installation. Remove the usage-widget part by hand.".into());
    }
    match (&b["previous"], &mut s["statusLine"]) {
        // Only what was changed is put back, so other fields edited since then stay.
        (Value::Object(old), Value::Object(line)) => {
            for key in ["type", "command"] {
                match old.get(key) {
                    Some(v) => drop(line.insert(key.into(), v.clone())),
                    None => drop(line.shift_remove(key)),
                }
            }
        }
        _ => drop(s.shift_remove("statusLine")),
    }
    write_settings(path, &s, &read)?;
    let _ = std::fs::remove_file(backup);
    Ok(())
}

/// `usage-widget --statusline`: pass stdin to the running widget. Prints nothing and never fails,
/// so it cannot disturb the user's own status line.
pub fn forward_stdin() {
    let mut buf = Vec::new();
    if std::io::stdin()
        .take(1 << 20)
        .read_to_end(&mut buf)
        .is_err()
    {
        return;
    }
    // PowerShell puts a byte order mark in front of what it passes on.
    if buf.starts_with(b"\xEF\xBB\xBF") {
        buf.drain(..3);
    }
    unsafe {
        let Ok(hwnd) = FindWindowW(crate::window::CLASS, None) else {
            return;
        };
        let data = COPYDATASTRUCT {
            dwData: COPYDATA_ID,
            cbData: buf.len() as u32,
            lpData: buf.as_mut_ptr().cast(),
        };
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps\usage-widget.exe";

    fn round_trip(name: &str, original: &str) -> (Value, String) {
        let d =
            std::env::temp_dir().join(format!("usage-widget-int-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (s, b) = (d.join("settings.json"), d.join("backup.json"));
        std::fs::write(&s, original).unwrap();
        install_at(&s, &b, EXE, true).unwrap();
        install_at(&s, &b, EXE, true).unwrap(); // Installing twice must not wrap twice.
        let during = serde_json::from_slice(&std::fs::read(&s).unwrap()).unwrap();
        uninstall_at(&s, &b).unwrap();
        let after = std::fs::read_to_string(&s).unwrap();
        std::fs::remove_dir_all(d).unwrap();
        (during, after)
    }

    #[test]
    fn install_and_uninstall_restore_the_file() {
        let plain = "{\n  \"zeta\": 1,\n  \"alpha\": {\n    \"b\": [\n      1\n    ]\n  }\n}\n";
        let (during, after) = round_trip("plain", plain);
        assert_eq!(
            during["statusLine"]["command"],
            "'C:/Apps/usage-widget.exe' --statusline"
        );
        assert_eq!(after, plain);

        let own = "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"~/my line.sh | cut -c1-9\",\n    \"padding\": 2\n  },\n  \"theme\": \"dark\"\n}\n";
        let (during, after) = round_trip("own", own);
        assert_eq!(during["statusLine"]["padding"], 2);
        assert!(
            during["statusLine"]["command"]
                .as_str()
                .unwrap()
                .contains("~/my line.sh | cut -c1-9")
        );
        assert_eq!(after, own);
    }

    #[test]
    fn edits_made_while_installed_survive_removal() {
        let d = std::env::temp_dir().join(format!("usage-widget-edit-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (f, b) = (d.join("settings.json"), d.join("backup.json"));
        std::fs::write(&f, r#"{"statusLine":{"type":"command","command":"mine"}}"#).unwrap();
        install_at(&f, &b, EXE, true).unwrap();
        let (mut s, stale) = read_settings(&f).unwrap();
        s["statusLine"]["padding"] = json!(2);
        s.insert("model".into(), json!("opus"));
        write_settings(&f, &s, &stale).unwrap();
        let lock = Lock::take(&f);
        assert!(d.join("settings.json.lock").is_dir());
        drop(lock);
        assert!(!d.join("settings.json.lock").exists());
        // What was read before that edit may no longer be written back over it.
        assert!(write_settings(&f, &s, &stale).is_err());
        uninstall_at(&f, &b).unwrap();
        assert_eq!(
            Value::Object(read_settings(&f).unwrap().0),
            json!({"statusLine": {"type": "command", "command": "mine", "padding": 2}, "model": "opus"})
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn user_changes_and_bad_files_are_respected() {
        let d = std::env::temp_dir().join(format!("usage-widget-int2-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (s, b) = (d.join("settings.json"), d.join("backup.json"));
        std::fs::write(&s, "{ broken").unwrap();
        assert!(install_at(&s, &b, EXE, true).is_err());
        assert_eq!(std::fs::read_to_string(&s).unwrap(), "{ broken");
        std::fs::write(&s, "{}").unwrap();
        install_at(&s, &b, EXE, true).unwrap();
        let edited = r#"{"statusLine":{"type":"command","command":"mine"}}"#;
        std::fs::write(&s, edited).unwrap();
        uninstall_at(&s, &b).unwrap();
        assert_eq!(std::fs::read_to_string(&s).unwrap(), edited);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Runs the composed command in the real shell and checks that the user's own status line
    /// sees the same input and that its output and exit code come through unchanged.
    #[test]
    fn composed_command_keeps_the_original_status_line_intact() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let d = std::env::temp_dir().join(format!("usage widget 'it' {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let input = "{\"a\":\"caf\u{e9} $HOME `x` \\\\n %s\",\n \"b\": 'q'}\n\n";
        let run = |exe: &str, args: &[&str], command: &str| {
            let mut c = Command::new(exe)
                .args(args)
                .arg(command)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
            let o = c.wait_with_output().unwrap();
            (
                String::from_utf8_lossy(&o.stdout).into_owned(),
                o.status.code(),
            )
        };
        let bash = r"C:\Program Files\Git\bin\bash.exe";
        if Path::new(bash).is_file() {
            // Stands in for the widget: records what it is given.
            let tap = d.join("tap.sh");
            std::fs::write(&tap, "#!/bin/sh\ncat > \"$(dirname \"$0\")/seen\"\n").unwrap();
            for original in [
                "cat | tr a-z A-Z; exit 3",
                "cat # trailing comment",
                "read -r l; printf '%s' \"$l\"",
            ] {
                let plain = run(bash, &["-c"], original);
                let wrapped = run(
                    bash,
                    &["-c"],
                    &wrap(&tap.display().to_string(), Some(original), true).unwrap(),
                );
                assert_eq!(plain, wrapped, "{original}");
                assert_eq!(std::fs::read_to_string(d.join("seen")).unwrap(), input);
            }
        }
        assert_eq!(wrap(EXE, Some("mine.ps1"), false), None);
        std::fs::remove_dir_all(d).unwrap();
    }
}
