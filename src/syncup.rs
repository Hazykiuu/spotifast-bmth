//! BMTH fork: songs played on this computer, written the way Spotify's
//! extended streaming history writes them, so SyncUp can read them. Only
//! plays here: Spotify keeps no record of them, while plays on other devices
//! are already in its own export and would count twice.

use std::path::Path;

use crate::api::models::Track;

pub const FILE: &str = "Streaming_History_Audio_Spotifast.json";

/// One play in Spotify's extended history format, dated at its end, in UTC
/// to the second, as Spotify dates them.
pub fn record(track: &Track, ms_played: u64, end: jiff::Timestamp) -> serde_json::Value {
    let ts = jiff::Timestamp::from_second(end.as_second()).unwrap_or(end);
    serde_json::json!({
        "ts": ts.to_string(),
        "platform": "Windows (Spotifast)",
        "ms_played": ms_played,
        "master_metadata_track_name": track.name,
        "master_metadata_album_artist_name": track.artists.first().map(|artist| artist.name.as_str()).unwrap_or(""),
        "master_metadata_album_album_name": track.album.as_ref().map(|album| album.name.as_str()).unwrap_or(""),
        "spotify_track_uri": track.uri,
    })
}

/// The exported plays, read from the file on the first new one.
#[derive(Default)]
pub struct Export {
    records: Option<Vec<serde_json::Value>>,
}

impl Export {
    /// Adds a play and hands the whole file to the writer, which replaces it
    /// in one move and finishes before the app exits.
    pub fn add(&mut self, files: &fastframe_file::Writer, path: &Path, record: serde_json::Value) {
        let records = self.records.get_or_insert_with(|| {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        });
        records.push(record);
        match serde_json::to_string_pretty(records) {
            Ok(text) => files.write_or(path, text, fastframe_file::Access::Private, || {
                log::warn!("could not write the SyncUp export")
            }),
            Err(error) => log::warn!("could not write the SyncUp export: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::api::models::{Album, ArtistRef, Track};

    fn throne() -> Track {
        Track {
            name: "Throne".into(),
            uri: "spotify:track:throne".into(),
            artists: vec![ArtistRef { name: "Bring Me The Horizon".into(), ..Default::default() }],
            album: Some(Album { name: "That's The Spirit".into(), ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn a_play_reads_like_spotify_history() {
        let end = jiff::Timestamp::from_millisecond(1_700_000_000_123).unwrap();
        let record = super::record(&throne(), 191_000, end);
        assert_eq!(record["ts"], "2023-11-14T22:13:20Z");
        assert_eq!(record["ms_played"], 191_000);
        assert_eq!(record["master_metadata_track_name"], "Throne");
        assert_eq!(record["master_metadata_album_artist_name"], "Bring Me The Horizon");
        assert_eq!(record["master_metadata_album_album_name"], "That's The Spirit");
        assert_eq!(record["platform"], "Windows (Spotifast)");
    }

    #[test]
    fn plays_add_up_in_one_file_that_survives_the_writer() {
        let dir = std::env::temp_dir().join(format!("spotifast-syncup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(super::FILE);
        let _ = std::fs::remove_file(&path);
        let files = fastframe_file::Writer::new();
        let mut export = super::Export::default();
        let end = jiff::Timestamp::now();
        export.add(&files, &path, super::record(&throne(), 1_000, end));
        export.add(&files, &path, super::record(&throne(), 2_000, end));
        assert!(files.flush(fastframe_file::FLUSH_TIMEOUT));
        let saved: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.len(), 2);
        // A new run reads what is there before adding to it.
        let mut again = super::Export::default();
        again.add(&files, &path, super::record(&throne(), 3_000, end));
        assert!(files.flush(fastframe_file::FLUSH_TIMEOUT));
        let saved: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.iter().map(|r| r["ms_played"].as_u64().unwrap()).collect::<Vec<_>>(), vec![1_000, 2_000, 3_000]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
