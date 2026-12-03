//! BMTH fork: a note about a song, written by its listener in
//! `curiosidades.json` in the config folder and shown under the big cover:
//! `{ "spotify:track:…": "…", "Throne": "…" }`. The URI is the key to use;
//! a title also works, but titles repeat across versions and re-recordings.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

pub const FILE: &str = "curiosidades.json";
/// How often the file is looked at again for changes.
const RECHECK_SECONDS: f64 = 2.0;

#[derive(Default)]
pub struct Curiosities {
    notes: BTreeMap<String, String>,
    stamp: Option<SystemTime>,
    checked_at: Option<f64>,
}

impl Curiosities {
    /// The note for a song, reading the file again only when it changed.
    pub fn note(&mut self, ctx: &egui::Context, path: &Path, uri: &str, title: &str) -> Option<String> {
        let now = ctx.input(|input| input.time);
        if self.checked_at.is_none_or(|at| now - at >= RECHECK_SECONDS) {
            self.checked_at = Some(now);
            let stamp = std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
            if stamp != self.stamp {
                self.stamp = stamp;
                self.notes = std::fs::read_to_string(path)
                    .ok()
                    .and_then(|text| serde_json::from_str(&text).map_err(|error| log::info!("{FILE}: {error}")).ok())
                    .unwrap_or_default();
            }
        }
        lookup(&self.notes, uri, title).map(str::to_owned)
    }
}

/// The note under the song's URI, else under its title in any case.
fn lookup<'a>(notes: &'a BTreeMap<String, String>, uri: &str, title: &str) -> Option<&'a str> {
    notes
        .get(uri)
        .or_else(|| notes.iter().find(|(key, _)| key.eq_ignore_ascii_case(title)).map(|(_, note)| note))
        .map(String::as_str)
        .filter(|note| !note.trim().is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_uri_comes_before_the_title() {
        let notes: std::collections::BTreeMap<String, String> = serde_json::from_str(
            r#"{"spotify:track:live": "Ao vivo em Wembley", "Throne": "Single de 2015", "Empty": " "}"#,
        )
        .unwrap();
        assert_eq!(super::lookup(&notes, "spotify:track:live", "Throne"), Some("Ao vivo em Wembley"));
        assert_eq!(super::lookup(&notes, "spotify:track:studio", "throne"), Some("Single de 2015"));
        assert_eq!(super::lookup(&notes, "spotify:track:x", "Empty"), None);
        assert_eq!(super::lookup(&notes, "spotify:track:x", "Other"), None);
    }
}
