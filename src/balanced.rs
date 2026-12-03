//! BMTH fork: a shuffle that spreads each artist across the list instead of
//! leaving runs of the same band, the way Spotify described its own in 2014.

use rand::Rng;
use rand::seq::SliceRandom;

/// `tracks` as (URI, main artist), returned as URIs in a balanced random
/// order: each artist's songs are shuffled and laid out evenly over the
/// list, starting at a random point. Artists with as many songs as each
/// other never play back to back.
pub fn balanced_order(tracks: Vec<(String, String)>) -> Vec<String> {
    let mut rng = rand::rng();
    let mut groups: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for (uri, artist) in tracks {
        let key = if artist.is_empty() { uri.clone() } else { artist.to_lowercase() };
        groups.entry(key).or_default().push(uri);
    }
    let mut placed: Vec<(f64, String)> = Vec::new();
    for (_, mut songs) in groups {
        songs.shuffle(&mut rng);
        let gap = 1.0 / songs.len() as f64;
        let start = rng.random_range(0.0..gap);
        placed.extend(songs.into_iter().enumerate().map(|(index, uri)| (start + gap * index as f64, uri)));
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    placed.into_iter().map(|(_, uri)| uri).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_song_stays_and_equal_artists_never_play_back_to_back() {
        let mut tracks = Vec::new();
        for artist in ["Bring Me The Horizon", "Dream, Ivory", "Mass of the Fermenting Dregs"] {
            for n in 0..5 {
                tracks.push((format!("spotify:track:{artist}{n}"), artist.to_string()));
            }
        }
        for _ in 0..200 {
            let order = super::balanced_order(tracks.clone());
            let mut sorted = order.clone();
            sorted.sort();
            let mut expected: Vec<String> = tracks.iter().map(|(uri, _)| uri.clone()).collect();
            expected.sort();
            assert_eq!(sorted, expected);
            let artist = |uri: &str| uri.trim_end_matches(char::is_numeric).to_string();
            assert!(order.windows(2).all(|pair| artist(&pair[0]) != artist(&pair[1])), "{order:?}");
        }
    }
}
