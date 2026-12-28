//! The server's own log, kept in memory since it started (the last [`KEEP`] bytes), for
//! `GET /api/v1/server/log`: whatever the log goes to (stderr and the journal on Linux,
//! `--log-file` on Windows), the `vesper` binary writes it through a [`Tee`] that keeps a copy
//! here. Nothing has to be readable on disk, so it works the same on every platform and
//! under any service account.

use protocol::LogTail;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

/// Bytes of log kept (older lines go).
pub const KEEP: usize = 4 << 20;
/// What `GET /server/log` gives without `maxBytes`.
pub const DEFAULT_TAIL: usize = 256 << 10;

/// The kept log.
#[derive(Default)]
pub struct LogBuffer {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    bytes: VecDeque<u8>,
    /// Bytes that no longer fit.
    dropped: u64,
}

impl LogBuffer {
    /// Adds what the log wrote.
    pub fn push(&self, b: &[u8]) {
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        i.bytes.extend(b);
        let over = i.bytes.len().saturating_sub(KEEP);
        if over > 0 {
            i.bytes.drain(..over);
            i.dropped += over as u64;
        }
    }

    /// The last `max` bytes at most, cut at a line's start, without terminal colours.
    pub fn tail(&self, max: usize) -> LogTail {
        let i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let len = i.bytes.len();
        let from = len.saturating_sub(max);
        let raw: Vec<u8> = i.bytes.range(from..).copied().collect();
        let (text, cut) = from_line_start(&raw, from > 0 || i.dropped > 0);
        LogTail {
            text: strip_ansi(&text),
            truncated: cut || from > 0 || i.dropped > 0,
            size: len as u64,
            source: "memory".into(),
            path: None,
            note: None,
        }
    }
}

/// The text of `raw`, from its first whole line when `partial` (its start may be in a line;
/// without a line break, all of it).
fn from_line_start(raw: &[u8], partial: bool) -> (String, bool) {
    let start = if partial {
        // No whole line after the first line break (one long line): the window as it is.
        match raw.iter().position(|&b| b == b'\n') {
            Some(p) if p + 1 < raw.len() => p + 1,
            _ => 0,
        }
    } else {
        0
    };
    (
        String::from_utf8_lossy(&raw[start..]).into_owned(),
        start > 0,
    )
}

/// `text` without ANSI escape sequences (a log written to a terminal has colours).
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            // Parameters and intermediates, up to the final byte (`@`..`~`).
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The process's kept log.
pub fn global() -> &'static LogBuffer {
    static LOG: OnceLock<LogBuffer> = OnceLock::new();
    LOG.get_or_init(LogBuffer::default)
}

/// A log writer that also keeps what it writes in [`global`].
pub struct Tee<W>(pub W);

impl<W: Write> Write for Tee<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.0.write(buf)?;
        global().push(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The log writer of one of the server's programs: `1` is its name, before each line kept in
/// [`global`] (the starter writes it before each line it writes).
pub struct Named<W>(pub W, pub &'static str);

impl<W: Write> Write for Named<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.0.write(buf)?;
        // (The log writes whole lines.)
        let mut kept = Vec::with_capacity(n + 16);
        for line in buf[..n].split_inclusive(|b| *b == b'\n') {
            kept.extend_from_slice(format!("[{}] ", self.1).as_bytes());
            kept.extend_from_slice(line);
        }
        global().push(&kept);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_starts_at_a_line_and_keeps_only_the_newest() {
        let b = LogBuffer::default();
        b.push(b"first line\nsecond line\n\x1b[32m INFO\x1b[0m third\n");
        let t = b.tail(1 << 20);
        assert_eq!(t.text, "first line\nsecond line\n INFO third\n");
        assert!(!t.truncated);
        assert_eq!(t.source, "memory");
        let t = b.tail(30);
        assert_eq!(t.text, " INFO third\n", "from the next whole line");
        assert!(t.truncated);
        // Past KEEP, the oldest bytes go.
        let line = format!("{}\n", "x".repeat(1023));
        for _ in 0..(KEEP / 1024 + 10) {
            b.push(line.as_bytes());
        }
        let t = b.tail(usize::MAX);
        assert!(t.truncated);
        assert_eq!(t.size as usize, KEEP);
        assert!(!t.text.contains("first"));
        assert!(t.text.lines().all(|l| l.len() == 1023), "whole lines only");
    }

    #[test]
    fn a_window_without_a_line_break_is_shown_as_it_is() {
        let b = LogBuffer::default();
        b.push(format!("{}\n", "y".repeat(100)).as_bytes());
        let t = b.tail(40);
        assert_eq!(t.text, format!("{}\n", "y".repeat(39)));
        assert!(t.truncated);
        b.push("z".repeat(100).as_bytes());
        assert_eq!(b.tail(10).text, "z".repeat(10), "no line break at all");
    }

    #[test]
    fn colours_are_stripped() {
        assert_eq!(
            strip_ansi("\x1b[2m2026-12-02\x1b[0m \x1b[1;33mWARN\x1b[0m done"),
            "2026-12-02 WARN done"
        );
        assert_eq!(strip_ansi("plain"), "plain");
    }
}
