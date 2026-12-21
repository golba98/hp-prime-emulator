//! Bounded capture of a helper's stderr that keeps both ends: the first bytes
//! (startup, configuration) and the last (what happened just before an exit
//! or crash), counting what was dropped between them.
//!
//! [`spawn`] also forwards each complete line to `tracing` at debug level
//! under the target `ppl_engine::helper`, so `PPL_LOG=debug` shows the
//! helper's own log beside the parent's.
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// First `head` bytes and last `tail` bytes of a stream.
#[derive(Debug, Clone)]
pub struct HeadTail {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    head_limit: usize,
    tail_limit: usize,
    omitted: u64,
}

impl HeadTail {
    pub fn new(head_limit: usize, tail_limit: usize) -> Self {
        Self {
            head: Vec::new(),
            tail: VecDeque::new(),
            head_limit,
            tail_limit,
            omitted: 0,
        }
    }
    pub fn push(&mut self, bytes: &[u8]) {
        let room = self
            .head_limit
            .saturating_sub(self.head.len())
            .min(bytes.len());
        let (head, rest) = bytes.split_at(room);
        self.head.extend_from_slice(head);
        if rest.is_empty() {
            return;
        }
        // Only the final `tail_limit` bytes of `rest` can survive.
        let skip = rest.len().saturating_sub(self.tail_limit);
        self.omitted += skip as u64;
        self.tail.extend(&rest[skip..]);
        let excess = self.tail.len().saturating_sub(self.tail_limit);
        if excess > 0 {
            self.tail.drain(..excess);
            self.omitted += excess as u64;
        }
    }
    /// Bytes dropped between head and tail.
    pub fn omitted(&self) -> u64 {
        self.omitted
    }
    pub fn truncated(&self) -> bool {
        self.omitted > 0
    }
    pub fn is_empty(&self) -> bool {
        self.head.is_empty() && self.tail.is_empty()
    }
    /// Head, a marker naming the omitted byte count when there is a gap,
    /// then tail.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = self.head.clone();
        if self.omitted > 0 {
            out.extend_from_slice(format!("\n[… {} bytes omitted …]\n", self.omitted).as_bytes());
        }
        out.extend(self.tail.iter());
        out
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes()).into_owned()
    }
    /// The last `n` non-empty lines, oldest first.
    pub fn last_lines(&self, n: usize) -> String {
        let text = self.text();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }
}

/// Reads `pipe` to its end on a thread, into a shared [`HeadTail`].
pub fn spawn(
    pipe: impl Read + Send + 'static,
    head: usize,
    tail: usize,
) -> (Arc<Mutex<HeadTail>>, JoinHandle<()>) {
    let shared = Arc::new(Mutex::new(HeadTail::new(head, tail)));
    let sink = shared.clone();
    let handle = std::thread::Builder::new()
        .name("helper-stderr".into())
        .spawn(move || read_into(pipe, &sink))
        .expect("spawn helper stderr reader");
    (shared, handle)
}

fn read_into(mut pipe: impl Read, sink: &Mutex<HeadTail>) {
    let mut buf = [0; 8192];
    let mut partial = Vec::new();
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if let Ok(mut captured) = sink.lock() {
            captured.push(chunk);
        }
        if tracing::enabled!(target: "ppl_engine::helper", tracing::Level::DEBUG) {
            partial.extend_from_slice(chunk);
            while let Some(end) = partial.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = partial.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim_end();
                if !line.is_empty() {
                    tracing::debug!(target: "ppl_engine::helper", "{line}");
                }
            }
            // A runaway line without newlines is not buffered forever.
            if partial.len() > 64 * 1024 {
                partial.clear();
            }
        }
    }
    if !partial.is_empty() {
        let line = String::from_utf8_lossy(&partial);
        tracing::debug!(target: "ppl_engine::helper", "{}", line.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_both_ends_and_counts_the_gap() {
        let mut capture = HeadTail::new(4, 6);
        capture.push(b"ab");
        assert_eq!(capture.text(), "ab");
        capture.push(b"cdefgh");
        assert_eq!(capture.text(), "abcdefgh");
        assert!(!capture.truncated());
        capture.push(b"ijklmnop");
        // head "abcd", tail keeps the last six of "efghijklmnop".
        assert_eq!(capture.omitted(), 6);
        assert_eq!(capture.text(), "abcd\n[… 6 bytes omitted …]\nklmnop");
        // A single huge write keeps only its end.
        capture.push(&[b'x'; 100]);
        assert_eq!(capture.omitted(), 6 + 100);
        assert!(capture.text().ends_with("xxxxxx"));
    }

    #[test]
    fn last_lines_skips_blank_lines() {
        let mut capture = HeadTail::new(1024, 1024);
        capture.push(b"one\n\ntwo\nthree\n\n");
        assert_eq!(capture.last_lines(2), "two\nthree");
        assert_eq!(capture.last_lines(10), "one\ntwo\nthree");
    }

    #[test]
    fn spawned_reader_collects_everything() {
        let data = b"line 1\nline 2\nno newline".to_vec();
        let (shared, handle) = spawn(std::io::Cursor::new(data), 1024, 1024);
        handle.join().unwrap();
        assert_eq!(shared.lock().unwrap().text(), "line 1\nline 2\nno newline");
    }
}
