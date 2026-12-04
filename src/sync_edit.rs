//! BMTH fork: timing a song's lyrics by hand. Each press marks where the
//! next line starts; the finished timing is saved as an LRC file in the
//! config's `letras` folder, which `fetch_lyrics` reads before any service.

use std::path::{Path, PathBuf};

pub const FOLDER: &str = "letras";

/// Where a track's own timed lyrics live.
pub fn file_for(config: &Path, uri: &str) -> Option<PathBuf> {
    let id = uri.strip_prefix("spotify:track:")?;
    id.chars().all(|c| c.is_ascii_alphanumeric()).then(|| config.join(FOLDER).join(format!("{id}.lrc")))
}

/// A timing under way: the lines to time and where each began.
pub struct SyncEdit {
    pub uri: String,
    pub lines: Vec<String>,
    pub stamps: Vec<u32>,
}

impl SyncEdit {
    /// Starts timing the non-empty lines of some lyrics.
    pub fn new(uri: String, lyrics: &crate::lyrics::Lyrics) -> Option<Self> {
        let lines: Vec<String> = lyrics.lines.iter().map(|line| line.text.trim().to_owned()).filter(|text| !text.is_empty()).collect();
        (!lines.is_empty()).then_some(Self { uri, lines, stamps: Vec::new() })
    }

    /// Marks the next line as starting at `position_ms`; true once every
    /// line has its start.
    pub fn stamp(&mut self, position_ms: u32) -> bool {
        if self.stamps.len() < self.lines.len() {
            let at = self.stamps.last().map_or(position_ms, |last| position_ms.max(*last));
            self.stamps.push(at);
        }
        self.done()
    }

    pub fn undo(&mut self) {
        self.stamps.pop();
    }

    pub fn done(&self) -> bool {
        self.stamps.len() == self.lines.len()
    }

    /// The line the next press starts, if any is left.
    pub fn next(&self) -> Option<&str> {
        self.lines.get(self.stamps.len()).map(String::as_str)
    }

    /// The timing as LRC text.
    pub fn lrc(&self) -> String {
        self.lines
            .iter()
            .zip(&self.stamps)
            .map(|(text, ms)| format!("[{:02}:{:02}.{:02}]{text}\n", ms / 60_000, ms / 1000 % 60, ms % 1000 / 10))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamps_become_lrc_that_reads_back() {
        let lyrics = crate::lyrics::Lyrics {
            lines: ["Throne", "", "Drown"].iter().map(|text| crate::lyrics::Line { text: text.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let mut edit = super::SyncEdit::new("spotify:track:abc".into(), &lyrics).unwrap();
        assert_eq!(edit.next(), Some("Throne"));
        assert!(!edit.stamp(12_340));
        edit.undo();
        assert!(!edit.stamp(12_340));
        assert!(edit.stamp(10_000), "a later line never starts before an earlier one");
        assert_eq!(edit.lrc(), "[00:12.34]Throne\n[00:12.34]Drown\n");
        let back = crate::lyrics::parse_lrc(&edit.lrc());
        assert_eq!(back[1].at_ms, Some(12_340));
        assert!(super::file_for(std::path::Path::new("c"), "spotify:track:abc").unwrap().ends_with("letras/abc.lrc"));
        assert!(super::file_for(std::path::Path::new("c"), "spotify:track:../x").is_none());
    }
}
