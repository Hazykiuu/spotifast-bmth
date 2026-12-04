//! BMTH fork: lyrics from Beautiful Lyrics (surfbryce), used with its
//! author's permission. Its service asks for the listener's Spotify access
//! token, so it is off unless the person turns it on.

use std::path::Path;
use std::time::Duration;

use crate::lyrics::{Line, Lyrics};

const API: &str = "https://beautiful-lyrics.socalifornian.live/lyrics";
const TIMEOUT: Duration = Duration::from_secs(8);

/// Lyrics for the Spotify track `id`, from the cache or the service. A
/// failed request is not remembered, so the next play asks again.
pub async fn fetch(http: &reqwest::Client, token: &str, cache_dir: &Path, id: &str) -> Option<Lyrics> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let path = cache_dir.join(format!("beautiful-{id}.json"));
    if let Some(cached) = crate::lyrics::cached(&path) {
        return cached;
    }
    let request = http
        .get(format!("{API}/{id}"))
        .bearer_auth(token)
        .header(reqwest::header::USER_AGENT, "Spotifast-BMTH")
        .send();
    let response = match tokio::time::timeout(TIMEOUT, request).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            log::info!("beautiful lyrics {id}: {error:#}");
            return None;
        }
        Err(_) => {
            log::info!("beautiful lyrics {id}: timed out");
            return None;
        }
    };
    if !response.status().is_success() {
        log::info!("beautiful lyrics {id}: {}", response.status());
        return None;
    }
    let Ok(Ok(body)) = tokio::time::timeout(TIMEOUT, response.text()).await else {
        log::info!("beautiful lyrics {id}: body not read");
        return None;
    };
    let found = if body.trim().is_empty() {
        None
    } else {
        let parsed = serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|json| parse(&json));
        if parsed.is_none() {
            log::info!("beautiful lyrics {id}: answer not understood");
        }
        parsed
    };
    crate::lyrics::store(&path, &found);
    found
}

fn ms(value: Option<&serde_json::Value>) -> Option<u32> {
    let seconds = value?.as_f64()?;
    (seconds >= 0.0).then(|| (seconds * 1000.0).round() as u32)
}

fn text_of(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// One sung line from syllables: a space comes before a syllable unless it
/// is part of the previous one's word, which also marks where words start.
fn syllable_line(vocal: &serde_json::Value) -> Option<Line> {
    let syllables = vocal.get("Syllables")?.as_array()?;
    let (mut text, mut roman, mut word_ms) = (String::new(), String::new(), Vec::new());
    for (index, syllable) in syllables.iter().enumerate() {
        let joined = index > 0 && syllable.get("IsPartOfWord").and_then(|v| v.as_bool()).unwrap_or(false);
        let piece = syllable.get("Text").and_then(|v| v.as_str()).unwrap_or("");
        if index > 0 && !joined {
            text.push(' ');
            roman.push(' ');
        }
        if !joined {
            word_ms.push(ms(syllable.get("StartTime"))?);
        }
        text.push_str(piece);
        roman.push_str(syllable.get("RomanizedText").and_then(|v| v.as_str()).unwrap_or(piece));
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let roman = roman.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    if word_ms.len() != text.split_whitespace().count() {
        word_ms.clear();
    }
    let at_ms = ms(vocal.get("StartTime")).or(word_ms.first().copied());
    Some(Line { at_ms, sub: (roman != text).then_some(roman), text, word_ms, ..Default::default() })
}

/// Whether a vocal belongs to the duet's other voice.
fn opposite(item: &serde_json::Value) -> bool {
    item.get("OppositeAligned").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Parses the service's answer: `Syllable`, `Line` or `Static` lyrics.
pub fn parse(json: &serde_json::Value) -> Option<Lyrics> {
    let kind = json.get("Type")?.as_str()?;
    let mut lines: Vec<Line> = match kind {
        "Static" => json
            .get("Lines")?
            .as_array()?
            .iter()
            .filter_map(|line| {
                Some(Line { at_ms: None, text: text_of(line, "Text")?, word_ms: Vec::new(), sub: text_of(line, "RomanizedText"), ..Default::default() })
            })
            .collect(),
        "Line" | "Syllable" => json
            .get("Content")?
            .as_array()?
            .iter()
            .filter(|item| item.get("Type").and_then(|v| v.as_str()) == Some("Vocal"))
            .filter_map(|item| {
                if kind == "Syllable" {
                    let mut line = syllable_line(item.get("Lead")?)?;
                    // Background vocals sit beside the lead, as lines of their own.
                    let background: Vec<String> = item
                        .get("Background")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten()
                        .filter_map(syllable_line)
                        .map(|line| line.text.trim_matches(['(', ')']).to_string())
                        .collect();
                    line.background = (!background.is_empty()).then(|| background.join(" "));
                    line.opposite = opposite(item);
                    Some(line)
                } else {
                    Some(Line {
                        at_ms: Some(ms(item.get("StartTime"))?),
                        text: text_of(item, "Text")?,
                        word_ms: Vec::new(),
                        sub: text_of(item, "RomanizedText"),
                        opposite: opposite(item),
                        ..Default::default()
                    })
                }
            })
            .collect(),
        _ => return None,
    };
    if lines.is_empty() {
        return None;
    }
    let synced = lines.iter().all(|line| line.at_ms.is_some());
    if synced {
        lines.sort_by_key(|line| line.at_ms);
    }
    Some(Lyrics { lines, synced, instrumental: false, ..Default::default() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn syllables_become_timed_words_with_their_reading() {
        let json = serde_json::json!({
            "Type": "Syllable", "StartTime": 0.0, "EndTime": 9.0,
            "Content": [
                {"Type": "Interlude", "StartTime": 0.0, "EndTime": 1.0},
                {"Type": "Vocal", "OppositeAligned": false, "Lead": {"StartTime": 1.0, "EndTime": 3.0, "Syllables": [
                    {"Text": "Can", "StartTime": 1.0, "EndTime": 1.4, "IsPartOfWord": false},
                    {"Text": "you", "StartTime": 1.4, "EndTime": 1.7, "IsPartOfWord": false},
                    {"Text": "fe", "StartTime": 1.7, "EndTime": 1.9, "IsPartOfWord": false},
                    {"Text": "el", "StartTime": 1.9, "EndTime": 2.2, "IsPartOfWord": true}
                ]}},
                {"Type": "Vocal", "OppositeAligned": false, "Lead": {"StartTime": 4.0, "EndTime": 5.0, "Syllables": [
                    {"Text": "青い", "RomanizedText": "aoi", "StartTime": 4.0, "EndTime": 5.0, "IsPartOfWord": false}
                ]}, "Background": [
                    {"StartTime": 4.2, "EndTime": 4.8, "Syllables": [
                        {"Text": "ooh", "StartTime": 4.2, "EndTime": 4.5, "IsPartOfWord": false},
                        {"Text": "ah", "StartTime": 4.5, "EndTime": 4.8, "IsPartOfWord": false}
                    ]}
                ]}
            ]
        });
        let lyrics = super::parse(&json).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines[0].text, "Can you feel");
        assert_eq!(lyrics.lines[0].word_ms, vec![1000, 1400, 1700]);
        assert_eq!(lyrics.lines[0].sub, None);
        assert_eq!(lyrics.lines[1].sub.as_deref(), Some("aoi"));
        assert_eq!(lyrics.lines[0].background, None);
        assert_eq!(lyrics.lines[1].background.as_deref(), Some("ooh ah"));
        assert!(!lyrics.lines[0].opposite);
    }

    #[test]
    fn line_and_static_lyrics_are_read() {
        let line = serde_json::json!({"Type": "Line", "StartTime": 0.0, "EndTime": 5.0, "Content": [
            {"Type": "Vocal", "OppositeAligned": true, "StartTime": 2.5, "EndTime": 4.0, "Text": "Throne"}
        ]});
        let lyrics = super::parse(&line).unwrap();
        assert_eq!(lyrics.lines[0].at_ms, Some(2500));
        assert!(lyrics.lines[0].opposite, "the duet's other voice");
        let plain = serde_json::json!({"Type": "Static", "Lines": [{"Text": "a"}, {"Text": "b"}]});
        assert!(!super::parse(&plain).unwrap().synced);
        assert!(super::parse(&serde_json::json!({"Type": "Other"})).is_none());
    }
}
