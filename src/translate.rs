//! BMTH fork: English under Japanese, Korean and Chinese lines, from
//! MyMemory's free service, which receives those lines' text. Off unless the
//! person turns it on; each song's translations are kept on disk.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use futures_util::StreamExt;

use crate::lyrics::Lyrics;

const API: &str = "https://api.mymemory.translated.net/get";
const TIMEOUT: Duration = Duration::from_secs(6);

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}')
}
fn is_hangul(c: char) -> bool {
    matches!(c, '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}')
}
fn is_han(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}')
}

/// Whether a line has words in one of the three scripts.
pub fn foreign(text: &str) -> bool {
    text.chars().any(|c| is_kana(c) || is_hangul(c) || is_han(c))
}

/// The song's language, from all its lines: kana means Japanese even
/// beside kanji, hangul Korean, and Han characters alone Chinese.
pub fn language(lyrics: &Lyrics) -> Option<&'static str> {
    let text = || lyrics.lines.iter().flat_map(|line| line.text.chars());
    if text().any(is_kana) {
        Some("ja")
    } else if text().any(is_hangul) {
        Some("ko")
    } else if text().any(is_han) {
        Some("zh-CN")
    } else {
        None
    }
}

/// Adds translations to the foreign lines of `lyrics`; true if any line got one.
pub async fn add(http: &reqwest::Client, cache_dir: &Path, uri: &str, lyrics: &mut Lyrics) -> bool {
    let Some(language) = language(lyrics) else { return false };
    let path = uri
        .strip_prefix("spotify:track:")
        .filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|id| cache_dir.join(format!("translate-{id}.json")));
    let mut known: HashMap<String, String> = path
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut wanted: Vec<String> = lyrics.lines.iter().map(|line| line.text.trim().to_owned()).filter(|text| foreign(text) && !known.contains_key(text)).collect();
    wanted.sort();
    wanted.dedup();
    if !wanted.is_empty() {
        let found: Vec<(String, Option<String>)> = futures_util::stream::iter(wanted)
            .map(|text| async move {
                let english = one(http, &text, language).await;
                (text, english)
            })
            .buffer_unordered(4)
            .collect()
            .await;
        let before = known.len();
        known.extend(found.into_iter().filter_map(|(text, english)| Some((text, english?))));
        if known.len() > before
            && let (Some(path), Ok(json)) = (&path, serde_json::to_string(&known))
        {
            let _ = std::fs::write(path, json);
        }
    }
    let mut any = false;
    for line in &mut lyrics.lines {
        if let Some(english) = known.get(line.text.trim()) {
            line.translation = Some(english.clone());
            any = true;
        }
    }
    any
}

async fn one(http: &reqwest::Client, text: &str, language: &str) -> Option<String> {
    let request = http.get(API).query(&[("q", text), ("langpair", &format!("{language}|en"))]).send();
    let response = tokio::time::timeout(TIMEOUT, request).await.ok()?.ok()?;
    let json: serde_json::Value = tokio::time::timeout(TIMEOUT, response.json()).await.ok()?.ok()?;
    if json.get("responseStatus").and_then(|v| v.as_u64()) != Some(200) {
        log::info!("translation refused: {}", json.get("responseDetails").unwrap_or(&serde_json::Value::Null));
        return None;
    }
    let english = json.pointer("/responseData/translatedText")?.as_str()?.trim();
    // A spent daily quota comes back as a warning in place of the text.
    (!english.is_empty() && !english.starts_with("MYMEMORY WARNING") && !foreign(english)).then(|| english.to_owned())
}

#[cfg(test)]
mod tests {
    fn lyrics(lines: &[&str]) -> crate::lyrics::Lyrics {
        crate::lyrics::Lyrics {
            lines: lines.iter().map(|text| crate::lyrics::Line { text: text.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_song_language_comes_from_its_scripts() {
        assert_eq!(super::language(&lyrics(&["青い空", "ひかり"])), Some("ja"));
        assert_eq!(super::language(&lyrics(&["사랑해"])), Some("ko"));
        assert_eq!(super::language(&lyrics(&["我爱你"])), Some("zh-CN"));
        assert_eq!(super::language(&lyrics(&["Throne"])), None);
        assert!(!super::foreign("Can you feel"));
    }
}
