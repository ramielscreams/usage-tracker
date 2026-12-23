//! Reads only the complete lines appended to a log since the last read.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Longer lines hold pasted images or tool output, never usage metadata. They are skipped.
const MAX_LINE: u64 = 4 << 20;

#[derive(Default)]
pub struct Tailer {
    offsets: HashMap<PathBuf, u64>,
}

impl Tailer {
    /// Calls `on_line` for each new complete line. A partial last line is left for the next call.
    pub fn read(&mut self, path: &Path, mut on_line: impl FnMut(&[u8])) -> std::io::Result<()> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let offset = self.offsets.entry(path.to_owned()).or_default();
        if len < *offset {
            *offset = 0; // Replaced or truncated. Consumers deduplicate by record id.
        }
        if len == *offset {
            return Ok(());
        }
        file.seek(SeekFrom::Start(*offset))?;
        let mut reader = BufReader::with_capacity(64 << 10, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let mut n = reader
                .by_ref()
                .take(MAX_LINE)
                .read_until(b'\n', &mut line)? as u64;
            if line.last() == Some(&b'\n') {
                line.pop();
                on_line(&line);
            } else if n == MAX_LINE {
                line = Vec::new();
                match skip_line(&mut reader)? {
                    Some(more) => n += more,
                    None => return Ok(()),
                }
            } else {
                return Ok(());
            }
            *offset += n;
        }
    }
}

/// Bytes up to and including the next newline, or `None` if the file ends first.
fn skip_line(r: &mut impl BufRead) -> std::io::Result<Option<u64>> {
    let mut total = 0;
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok(None);
        }
        let (used, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        r.consume(used);
        total += used as u64;
        if done {
            return Ok(Some(total));
        }
    }
}

/// Every `.jsonl` file below `root` modified at or after `since` (Unix ms).
pub fn recent_logs(root: &Path, since: i64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                dirs.push(e.path());
            } else if is_log(&e.path())
                && meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .is_some_and(|d| d.as_millis() as i64 >= since)
            {
                out.push(e.path());
            }
        }
    }
    out
}

pub fn is_log(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "jsonl")
}

pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    memchr::memmem::find(hay, needle).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("usage-widget-{}-{name}.jsonl", std::process::id()))
    }
    fn lines(t: &mut Tailer, p: &Path) -> Vec<String> {
        let mut v = vec![];
        t.read(p, |l| v.push(String::from_utf8_lossy(l).into_owned()))
            .unwrap();
        v
    }

    #[test]
    fn appended_partial_and_truncated() {
        let p = temp("tail");
        let mut t = Tailer::default();
        std::fs::write(&p, "a\nb\npart").unwrap();
        assert_eq!(lines(&mut t, &p), ["a", "b"]);
        assert!(lines(&mut t, &p).is_empty());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"ial\nc\n")
            .unwrap();
        assert_eq!(lines(&mut t, &p), ["partial", "c"]);
        std::fs::write(&p, "x\n").unwrap();
        assert_eq!(lines(&mut t, &p), ["x"]);
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn oversized_line_is_skipped_without_losing_the_next() {
        let p = temp("big");
        let mut data = vec![b'z'; MAX_LINE as usize + 100_000];
        data.extend_from_slice(b"\nok\n");
        std::fs::write(&p, data).unwrap();
        let mut t = Tailer::default();
        assert_eq!(lines(&mut t, &p), ["ok"]);
        assert!(lines(&mut t, &p).is_empty());
        std::fs::remove_file(p).unwrap();
    }
}
