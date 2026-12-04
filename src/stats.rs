//! BMTH fork: listening statistics for 7 days, 30 days and all time, from
//! the SyncUp export (every play here with the time heard) or, without it,
//! from the local history (its last 500 plays, each counted whole).

use std::collections::HashMap;

/// One play: when it ended, how long was heard, what and by whom.
pub struct Listen {
    pub at: jiff::Timestamp,
    pub ms: u64,
    pub track: String,
    pub artist: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Top {
    pub name: String,
    pub plays: u32,
    pub minutes: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Period {
    pub label: &'static str,
    pub minutes: u64,
    pub plays: u32,
    pub tracks: Vec<Top>,
    pub artists: Vec<Top>,
}

/// The plays in a SyncUp export's text.
pub fn from_export(text: &str) -> Vec<Listen> {
    let Ok(records) = serde_json::from_str::<Vec<serde_json::Value>>(text) else {
        return Vec::new();
    };
    records
        .iter()
        .filter_map(|record| {
            let text = |key: &str| record.get(key).and_then(|v| v.as_str()).unwrap_or("").to_owned();
            Some(Listen {
                at: record.get("ts")?.as_str()?.parse().ok()?,
                ms: record.get("ms_played")?.as_u64()?,
                track: text("master_metadata_track_name"),
                artist: text("master_metadata_album_artist_name"),
            })
        })
        .collect()
}

/// The plays in the local history, each counted as the whole song.
pub fn from_history(plays: &[crate::api::models::PlayHistory]) -> Vec<Listen> {
    plays
        .iter()
        .filter_map(|play| {
            Some(Listen {
                at: play.played_at.as_deref()?.parse().ok()?,
                ms: u64::from(play.track.duration_ms),
                track: play.track.name.clone(),
                artist: play.track.artists.first().map(|artist| artist.name.clone()).unwrap_or_default(),
            })
        })
        .collect()
}

/// The three periods, each with its five most played songs and artists.
pub fn periods(listens: &[Listen], now: jiff::Timestamp) -> Vec<Period> {
    [("7 dias", Some(7)), ("30 dias", Some(30)), ("Sempre", None)]
        .into_iter()
        .map(|(label, days)| {
            let since = days.and_then(|days: i64| now.checked_sub(jiff::SignedDuration::from_hours(days * 24)).ok());
            let within: Vec<&Listen> = listens.iter().filter(|listen| since.is_none_or(|since| listen.at >= since)).collect();
            Period {
                label,
                minutes: within.iter().map(|listen| listen.ms).sum::<u64>() / 60_000,
                plays: within.len() as u32,
                tracks: top(&within, |listen| format!("{} · {}", listen.track, listen.artist)),
                artists: top(&within, |listen| listen.artist.clone()),
            }
        })
        .collect()
}

fn top(listens: &[&Listen], key: impl Fn(&Listen) -> String) -> Vec<Top> {
    let mut counts: HashMap<String, (u32, u64)> = HashMap::new();
    for listen in listens {
        let entry = counts.entry(key(listen)).or_default();
        entry.0 += 1;
        entry.1 += listen.ms;
    }
    let mut tops: Vec<Top> = counts.into_iter().map(|(name, (plays, ms))| Top { name, plays, minutes: ms / 60_000 }).collect();
    tops.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.minutes.cmp(&a.minutes)).then(a.name.cmp(&b.name)));
    tops.truncate(5);
    tops
}

#[cfg(test)]
mod tests {
    #[test]
    fn periods_count_minutes_and_rank_the_most_played() {
        let text = r#"[
            {"ts":"2026-12-01T10:00:00Z","ms_played":240000,"master_metadata_track_name":"Throne","master_metadata_album_artist_name":"BMTH"},
            {"ts":"2026-12-02T10:00:00Z","ms_played":120000,"master_metadata_track_name":"Throne","master_metadata_album_artist_name":"BMTH"},
            {"ts":"2026-11-01T10:00:00Z","ms_played":180000,"master_metadata_track_name":"Ribs","master_metadata_album_artist_name":"Lorde"},
            {"ts":"broken","ms_played":1}
        ]"#;
        let listens = super::from_export(text);
        assert_eq!(listens.len(), 3);
        let periods = super::periods(&listens, "2026-12-03T00:00:00Z".parse().unwrap());
        assert_eq!((periods[0].plays, periods[0].minutes), (2, 6));
        assert_eq!(periods[0].tracks[0].name, "Throne · BMTH");
        assert_eq!(periods[2].plays, 3);
        assert_eq!(periods[2].artists[0].name, "BMTH");
        assert_eq!(periods[2].artists[1].name, "Lorde");
    }
}
