//! BMTH fork: word-timed lyrics from NetEase Cloud Music's public web API.
//! Used only when Spotify's lyrics carry no word timing. One search and one
//! lyric request per song, cached like LRCLIB's answers.

use std::path::Path;
use std::time::Duration;

use crate::lyrics::{Line, Lyrics, Query};

const API: &str = "https://music.163.com/api";
const TIMEOUT: Duration = Duration::from_secs(8);
/// A recording more than this far off in length is another version.
const DURATION_SLACK_MS: u64 = 3_000;

/// Word-timed lyrics for `query`, or `None` when NetEase has none, the match
/// is doubtful, or the service fails.
pub async fn fetch(http: &reqwest::Client, cache_dir: &Path, query: &Query) -> Option<Lyrics> {
    let path = cache_dir.join(format!("netease3-{}.json", crate::lyrics::cache_key(query)));
    if let Some(cached) = crate::lyrics::cached(&path) {
        return cached;
    }
    // A failed request is not remembered, so the next play tries again.
    let found = match tokio::time::timeout(TIMEOUT, lookup(http, query)).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => {
            log::info!("netease lyrics: {error:#}");
            return None;
        }
        Err(_) => {
            log::info!("netease lyrics: timed out");
            return None;
        }
    };
    if found.is_none() {
        log::info!("netease lyrics: no match for {} - {}", query.artist, query.title);
    }
    crate::lyrics::store(&path, &found);
    found
}

async fn lookup(http: &reqwest::Client, query: &Query) -> reqwest::Result<Option<Lyrics>> {
    let title = crate::lyrics::clean_title(&query.title);
    let artist = crate::lyrics::clean_artist(&query.artist);
    if title.is_empty() || artist.is_empty() {
        return Ok(None);
    }
    let search: serde_json::Value = get(http, "/search/get", &[("s", &format!("{artist} {title}")), ("type", "1"), ("limit", "10")]).await?;
    let Some(id) = pick(&search, &artist, &title, query.duration_ms) else {
        return Ok(None);
    };
    let lyric: serde_json::Value =
        get(http, "/song/lyric", &[("id", &id.to_string()), ("lv", "1"), ("yv", "1"), ("rv", "-1")]).await?;
    Ok(assemble(&lyric))
}

/// Word-timed YRC lines, else plain LRC lines, with romaji under each line
/// when NetEase has it. `None` unless there are word times or romaji: plain
/// lines alone add nothing over Spotify's and LRCLIB's.
fn assemble(lyric: &serde_json::Value) -> Option<Lyrics> {
    let text = |key: &str| lyric.pointer(&format!("/{key}/lyric")).and_then(|v| v.as_str()).unwrap_or("");
    let romaji = crate::lyrics::parse_lrc(text("romalrc"));
    let mut lyrics = parse_yrc(text("yrc"));
    if lyrics.is_none() && !romaji.is_empty() {
        let lines: Vec<Line> = crate::lyrics::parse_lrc(text("lrc")).into_iter().filter(|line| !line.text.is_empty() && !is_credit(&line.text)).collect();
        lyrics = (!lines.is_empty()).then_some(Lyrics { lines, synced: true, instrumental: false, ..Default::default() });
    }
    let mut lyrics = lyrics?;
    for line in &mut lyrics.lines {
        let at = line.at_ms.unwrap_or(0);
        line.sub = romaji
            .iter()
            .filter(|r| !r.text.is_empty() && r.at_ms.is_some_and(|ms| ms.abs_diff(at) <= 600))
            .min_by_key(|r| r.at_ms.unwrap_or(0).abs_diff(at))
            .map(|r| r.text.clone())
            .filter(|sub| sub != &line.text);
    }
    Some(lyrics)
}

async fn get(http: &reqwest::Client, path: &str, query: &[(&str, &str)]) -> reqwest::Result<serde_json::Value> {
    http.get(format!("{API}{path}"))
        .query(query)
        .header(reqwest::header::USER_AGENT, "Spotifast")
        .header(reqwest::header::REFERER, "https://music.163.com/")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}

fn squash(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The search result by the same artist, with the same title and length.
fn pick(search: &serde_json::Value, artist: &str, title: &str, duration_ms: u32) -> Option<u64> {
    let (artist, title) = (squash(artist), squash(title));
    search.pointer("/result/songs")?.as_array()?.iter().find_map(|song| {
        let name = squash(&crate::lyrics::clean_title(song.get("name")?.as_str()?));
        let by = song.get("artists")?.as_array()?.iter().any(|a| a.get("name").and_then(|n| n.as_str()).is_some_and(|n| squash(n) == artist));
        let length = song.get("duration")?.as_u64()?;
        let close = duration_ms == 0 || length.abs_diff(u64::from(duration_ms)) <= DURATION_SLACK_MS;
        (by && name == title && close).then(|| song.get("id")?.as_u64())?
    })
}

/// Parses YRC: `[start,length](word start,length,0)word(...)word` per line,
/// times in milliseconds. JSON credit lines are skipped. `None` unless some
/// line has its words timed.
pub fn parse_yrc(text: &str) -> Option<Lyrics> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let Some(rest) = raw.trim().strip_prefix('[') else { continue };
        let Some((head, mut body)) = rest.split_once(']') else { continue };
        let Some(at_ms) = head.split(',').next().and_then(|n| n.trim().parse::<u32>().ok()) else { continue };
        let mut text = String::new();
        let mut word_ms = Vec::new();
        while let Some(open) = body.find('(') {
            let Some(close) = body[open..].find(')').map(|c| open + c) else { break };
            let start = body[open + 1..close].split(',').next().and_then(|n| n.trim().parse::<u32>().ok());
            let next = body[close + 1..].find('(').map_or(body.len(), |n| close + 1 + n);
            let token = &body[close + 1..next];
            if let Some(start) = start {
                if token.starts_with(|c: char| !c.is_whitespace()) && (text.is_empty() || text.ends_with(char::is_whitespace)) {
                    word_ms.push(start);
                }
            }
            text.push_str(token);
            body = &body[next..];
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || is_credit(&text) {
            continue;
        }
        if word_ms.len() != text.split_whitespace().count() {
            word_ms.clear();
        }
        lines.push(Line { at_ms: Some(at_ms), text, word_ms, sub: None, ..Default::default() });
    }
    lines.sort_by_key(|line| line.at_ms);
    lines.iter().any(|line| !line.word_ms.is_empty()).then_some(Lyrics { lines, synced: true, instrumental: false, ..Default::default() })
}

/// Who a credit line names, in the songs whose credits are in English.
const ROLES: [&str; 14] = [
    "producer", "produced", "writer", "written", "artist", "composer", "composed", "lyrics", "lyricist", "samples", "drums", "bass", "guitar", "vocals",
];

/// Credit lines such as "作词 : ..." ("lyrics by") or "Producers：...".
fn is_credit(text: &str) -> bool {
    let head: String = text.chars().take(8).collect();
    let chinese = (head.contains(':') || head.contains('：')) && head.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let role = text.split_once([':', '：']).map(|(role, _)| role.trim().to_lowercase());
    chinese || role.is_some_and(|role| ROLES.iter().any(|known| role.starts_with(known)))
}

/// Whether `theirs` is timed to the same recording as `ours`: the lines both
/// have start within a second of each other, by the median. Lyrics with no
/// line in common cannot tell, and pass.
pub fn same_timing(ours: &Lyrics, theirs: &Lyrics) -> bool {
    let starts = |lyrics: &Lyrics| -> Vec<(String, u32)> {
        lyrics.lines.iter().filter_map(|line| Some((squash(&line.text), line.at_ms?))).filter(|(text, _)| !text.is_empty()).collect()
    };
    let theirs = starts(theirs);
    let mut apart: Vec<u32> = starts(ours)
        .iter()
        .filter_map(|(text, at)| theirs.iter().filter(|(other, _)| other == text).map(|(_, ms)| ms.abs_diff(*at)).min())
        .collect();
    apart.sort_unstable();
    apart.get(apart.len() / 2).is_none_or(|median| *median <= 1_000)
}

#[cfg(test)]
mod tests {
    #[test]
    fn yrc_lines_keep_word_starts_and_drop_credits() {
        let lyrics = super::parse_yrc(
            "{\"t\":0,\"c\":[{\"tx\":\"作词: \"}]}\n[500,900](500,100,0)作词 : (600,100,0)Oli\n[1000,2000](1000,400,0)Can (1400,300,0)you (1700,500,0)fe(1900,300,0)el",
        )
        .unwrap();
        assert_eq!(lyrics.lines.len(), 1);
        assert_eq!(lyrics.lines[0].text, "Can you feel");
        assert_eq!(lyrics.lines[0].word_ms, vec![1000, 1400, 1700]);
        assert!(super::parse_yrc("[0,1]plain").is_none());
    }

    #[test]
    fn english_credits_are_not_sung() {
        for credit in ["Producers：Mike Dean/Kanye West", "Writer：Kanye West", "Artist（Band）:Radiohead", "作词 : Oli"] {
            assert!(super::is_credit(credit), "{credit}");
        }
        for sung in ["Can you feel my heart", "I said: go", "Basslines in my head"] {
            assert!(!super::is_credit(sung), "{sung}");
        }
    }

    #[test]
    fn lyrics_timed_to_another_recording_are_told_apart() {
        let timed = |starts: [u32; 3]| crate::lyrics::Lyrics {
            lines: ["Drown", "Save me", "Throne"].iter().zip(starts).map(|(text, at)| super::Line { at_ms: Some(at), text: text.to_string(), ..Default::default() }).collect(),
            synced: true,
            ..Default::default()
        };
        let ours = timed([10_000, 20_000, 30_000]);
        assert!(super::same_timing(&ours, &timed([10_300, 20_200, 55_000])), "one line apart is a repeat, not a shift");
        assert!(!super::same_timing(&ours, &timed([10_000, 41_000, 51_000])));
        assert!(super::same_timing(&ours, &crate::lyrics::Lyrics::default()), "nothing to compare");
    }

    #[test]
    fn romaji_rides_under_lines_without_word_times() {
        let lyric = serde_json::json!({
            "lrc": {"lyric": "[00:01.00]作词 : 吉野\n[00:01.02]待ち望うけさ\n[00:04.21]追いかけても"},
            "romalrc": {"lyric": "[00:01.018]ma chi bo u ke sa\n[00:04.211]o i ka ke te mo"},
            "yrc": {"lyric": ""}
        });
        let lyrics = super::assemble(&lyric).unwrap();
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].sub.as_deref(), Some("ma chi bo u ke sa"));
        assert_eq!(lyrics.lines[1].sub.as_deref(), Some("o i ka ke te mo"));
        assert!(super::assemble(&serde_json::json!({"lrc": {"lyric": "[00:01.00]plain"}})).is_none());
    }

    #[test]
    fn only_the_same_song_and_length_is_picked() {
        let search = serde_json::json!({"result": {"songs": [
            {"id": 1, "name": "Throne (Live)", "duration": 250000, "artists": [{"name": "Bring Me The Horizon"}]},
            {"id": 2, "name": "Throne", "duration": 191000, "artists": [{"name": "Someone Else"}]},
            {"id": 3, "name": "Throne", "duration": 191500, "artists": [{"name": "Bring Me The Horizon"}]},
        ]}});
        assert_eq!(super::pick(&search, "Bring Me The Horizon", "Throne", 191_000), Some(3));
        assert_eq!(super::pick(&search, "Bring Me The Horizon", "Throne", 120_000), None);
    }
}
