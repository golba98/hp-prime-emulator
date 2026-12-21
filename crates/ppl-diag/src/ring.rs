//! The most recent log lines, kept in memory for crash reports and the
//! GUI's Diagnostics window.

use std::collections::VecDeque;
use std::sync::Mutex;

pub const CAPACITY: usize = 512;

static RING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Held by tests that fill the shared ring and read it back: run in
/// parallel, one test's lines push the other's out of the newest few.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn push(line: impl Into<String>) {
    let line = line.into();
    let mut ring = RING.lock().unwrap_or_else(|p| p.into_inner());
    if ring.len() == CAPACITY {
        ring.pop_front();
    }
    ring.push_back(line);
}

/// Up to `limit` of the newest lines, oldest first. Never blocks: a panic
/// hook may run while another thread holds the lock.
pub fn recent(limit: usize) -> Vec<String> {
    match RING.try_lock() {
        Ok(ring) => ring
            .iter()
            .skip(ring.len().saturating_sub(limit))
            .cloned()
            .collect(),
        Err(std::sync::TryLockError::Poisoned(p)) => {
            let ring = p.into_inner();
            ring.iter()
                .skip(ring.len().saturating_sub(limit))
                .cloned()
                .collect()
        }
        Err(std::sync::TryLockError::WouldBlock) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_only_the_newest_lines() {
        let _ring = super::TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        for i in 0..super::CAPACITY + 10 {
            super::push(format!("ring-test {i}"));
        }
        let recent = super::recent(3);
        assert_eq!(recent.len(), 3);
        assert_eq!(
            recent.last().map(String::as_str),
            Some(format!("ring-test {}", super::CAPACITY + 9).as_str())
        );
        assert!(super::recent(usize::MAX).len() <= super::CAPACITY);
    }
}
