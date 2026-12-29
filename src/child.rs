//! Runs a provider's own CLI briefly and exchanges JSON lines with it.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::Value;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

pub struct JsonChild {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    deadline: Instant,
    job: HANDLE,
}

impl JsonChild {
    pub fn spawn(
        exe: &Path,
        args: &[&str],
        cwd: &Path,
        timeout: Duration,
    ) -> std::io::Result<Self> {
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
        // A widget started from inside an agent session must not look like part of that session.
        for (k, _) in std::env::vars_os() {
            let name = k.to_string_lossy().to_ascii_uppercase();
            let keep = matches!(name.as_str(), "CLAUDE_CONFIG_DIR" | "CODEX_HOME");
            if !keep
                && ["CLAUDE", "ANTHROPIC_", "CODEX_"]
                    .iter()
                    .any(|p| name.starts_with(p))
            {
                cmd.env_remove(&k);
            }
        }
        let mut child = cmd.spawn()?;
        // The job ends the CLI and anything it started if the widget exits or crashes.
        let job = unsafe {
            let job = CreateJobObjectW(None, None).unwrap_or_default();
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of_val(&info) as u32,
            );
            let _ = AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()));
            job
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout is piped");
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            lines,
            deadline: Instant::now() + timeout,
            job,
        })
    }

    pub fn send(&mut self, v: &Value) -> bool {
        self.stdin
            .as_mut()
            .is_some_and(|s| writeln!(s, "{v}").and_then(|_| s.flush()).is_ok())
    }

    /// Wait at most this much longer, for answers that are not essential.
    pub fn hurry(&mut self, left: Duration) {
        self.deadline = self.deadline.min(Instant::now() + left);
    }

    /// Next message, or `None` on timeout or exit.
    pub fn recv(&mut self) -> Option<Value> {
        self.lines
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .ok()
    }
}

impl Drop for JsonChild {
    fn drop(&mut self) {
        // Closing stdin asks both CLIs to exit cleanly; the job ends them if they do not.
        self.stdin = None;
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        unsafe {
            let _ = CloseHandle(self.job);
        }
        let _ = self.child.kill(); // In case it could not be put in the job.
        let _ = self.child.wait();
    }
}
