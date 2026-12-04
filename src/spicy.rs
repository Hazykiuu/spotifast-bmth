//! BMTH fork: lyrics from Spicy Lyrics (Spikerko), used with its author's
//! permission. Its answers are Beautiful Lyrics' format, packed. It asks for
//! the listener's Spotify access token, so it is off unless turned on. When
//! the service wants its browser check passed, it gets no answer from here:
//! that check is left alone.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::lyrics::Lyrics;

const API: &str = "https://api.spicylyrics.org/query";
const CLIENT_VERSION: &str = "6.6.10";
const TIMEOUT: Duration = Duration::from_secs(8);

/// Lyrics for the Spotify track `id`, from the cache or the service. A
/// failed request is not remembered, so the next play asks again.
pub async fn fetch(http: &reqwest::Client, token: &str, cache_dir: &Path, id: &str) -> Option<Lyrics> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let path = cache_dir.join(format!("spicy-{id}.json"));
    if let Some(cached) = crate::lyrics::cached(&path) {
        return cached;
    }
    let body = serde_json::json!({
        "queries": [{ "operation": "lyrics", "variables": { "id": id, "auth": "SpicyLyrics-WebAuth" } }],
        "client": { "version": CLIENT_VERSION },
    });
    let request = http
        .post(API)
        .header("X-mode", "2")
        .header("SpicyLyrics-Version", CLIENT_VERSION)
        .header("SpicyLyrics-WebAuth", format!("Bearer {token}"))
        .json(&body)
        .send();
    let response = match tokio::time::timeout(TIMEOUT, request).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            log::info!("spicy lyrics {id}: {error:#}");
            return None;
        }
        Err(_) => {
            log::info!("spicy lyrics {id}: timed out");
            return None;
        }
    };
    if !response.status().is_success() {
        log::info!("spicy lyrics {id}: {}", response.status());
        return None;
    }
    let Ok(Ok(json)) = tokio::time::timeout(TIMEOUT, response.json::<Value>()).await else {
        log::info!("spicy lyrics {id}: answer not read");
        return None;
    };
    let result = json
        .get("queries")
        .and_then(Value::as_array)
        .and_then(|jobs| jobs.iter().find(|job| job.get("operationId").and_then(Value::as_str) == Some("0")))
        .and_then(|job| job.get("result"))?;
    let status = result.get("httpStatus").and_then(Value::as_u64).unwrap_or(0);
    let found = match status {
        200 => {
            let parsed = result.get("data").and_then(|data| unpack(data).or_else(|| Some(data.clone()))).and_then(|data| crate::beautiful::parse(&data));
            if parsed.is_none() {
                log::info!("spicy lyrics {id}: answer not understood");
            }
            parsed
        }
        404 => None,
        _ => {
            let check = result.get("clientValidationState");
            log::info!("spicy lyrics {id}: status {status}, check {check:?}");
            return None;
        }
    };
    crate::lyrics::store(&path, &found);
    found
}

/// Reads an SLObjPack payload: `[values, stream]`, where the stream holds
/// indexes into `values` and opcodes for objects (-1), arrays (-2), arrays
/// of same-keyed objects (-3), `[]` (-4), one-item arrays (-5) and `{}` (-6).
pub fn unpack(packed: &Value) -> Option<Value> {
    let [values, stream] = packed.as_array()?.as_slice() else {
        return None;
    };
    let values = values.as_array()?;
    let stream: Vec<i64> = stream.as_array()?.iter().map(Value::as_i64).collect::<Option<_>>()?;
    let mut at = 0;
    let value = decode(values, &stream, &mut at, 0)?;
    (at == stream.len()).then_some(value)
}

fn decode(values: &[Value], stream: &[i64], at: &mut usize, depth: u32) -> Option<Value> {
    if depth > 512 {
        return None;
    }
    let next = |at: &mut usize| {
        let op = *stream.get(*at)?;
        *at += 1;
        Some(op)
    };
    let op = next(at)?;
    let pointer = |op: i64| values.get(usize::try_from(op).ok()?).cloned();
    let key = |op: i64| pointer(op)?.as_str().map(str::to_owned);
    // Counts can't ask for more than the stream still holds.
    let count = |n: i64| usize::try_from(n).ok().filter(|n| *n <= stream.len());
    match op {
        0.. => pointer(op),
        -1 => {
            let n = count(next(at)?)?;
            let keys: Vec<String> = (0..n).map(|_| next(at).and_then(key)).collect::<Option<_>>()?;
            let mut object = serde_json::Map::new();
            for k in keys {
                object.insert(k, decode(values, stream, at, depth + 1)?);
            }
            Some(Value::Object(object))
        }
        -2 => {
            let n = count(next(at)?)?;
            (0..n).map(|_| decode(values, stream, at, depth + 1)).collect::<Option<Vec<_>>>().map(Value::Array)
        }
        -3 => {
            let items = count(next(at)?)?;
            let n = count(next(at)?)?;
            let keys: Vec<String> = (0..n).map(|_| next(at).and_then(key)).collect::<Option<_>>()?;
            let mut array = Vec::with_capacity(items);
            for _ in 0..items {
                let mut object = serde_json::Map::new();
                for k in &keys {
                    object.insert(k.clone(), decode(values, stream, at, depth + 1)?);
                }
                array.push(Value::Object(object));
            }
            Some(Value::Array(array))
        }
        -4 => Some(Value::Array(Vec::new())),
        -5 => Some(Value::Array(vec![decode(values, stream, at, depth + 1)?])),
        -6 => Some(Value::Object(serde_json::Map::new())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_packed_answer_unpacks_to_the_lyrics() {
        // {"Type":"Line","Content":[{"Type":"Vocal","StartTime":2.5,"Text":"Throne"},
        //  {"Type":"Vocal","StartTime":4,"Text":"Drown"}],"Empty":[],"One":[{}]}
        let values = json!(["Type", "Vocal", "StartTime", "Text", "Line", "Content", 2.5, "Throne", 4, "Drown", "Empty", "One"]);
        let stream = json!([-1, 4, 0, 5, 10, 11, 4, -3, 2, 3, 0, 2, 3, 1, 6, 7, 1, 8, 9, -4, -5, -6]);
        let unpacked = super::unpack(&json!([values, stream])).unwrap();
        assert_eq!(unpacked["Content"][1]["Text"], "Drown");
        assert_eq!(unpacked["One"], json!([{}]));
        let lyrics = crate::beautiful::parse(&unpacked).unwrap();
        assert_eq!(lyrics.lines[0].text, "Throne");
        assert_eq!(lyrics.lines[0].at_ms, Some(2500));
    }

    #[test]
    fn broken_packs_are_refused() {
        assert!(super::unpack(&json!([["a"], [5]])).is_none(), "pointer past the values");
        assert!(super::unpack(&json!([["a"], [0, 0]])).is_none(), "data left over");
        assert!(super::unpack(&json!([["a"], [-2, 99999999]])).is_none(), "count past the stream");
        assert!(super::unpack(&json!("x")).is_none());
    }
}
