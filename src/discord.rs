//! BMTH fork: "Listening to" on the person's Discord profile, through the
//! Discord app's local pipe. Only the song's title, artist, cover and times
//! go to it, under the application ID the person made for this.

use std::io::{Read, Write};
use std::sync::mpsc;

/// What the profile shows; `None` clears it.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<String>,
    /// When the song started and will end, in Unix milliseconds.
    pub start_ms: i64,
    pub end_ms: i64,
}

/// The worker talking to Discord; dropping it closes the pipe, which
/// clears the profile.
pub struct Presence {
    pub app_id: String,
    updates: mpsc::Sender<Option<Activity>>,
}

impl Presence {
    pub fn start(app_id: String) -> Self {
        let (updates, receiver) = mpsc::channel::<Option<Activity>>();
        let id = app_id.clone();
        let _ = std::thread::Builder::new().name("bmth-discord".into()).spawn(move || {
            let mut pipe: Option<std::fs::File> = None;
            while let Ok(mut latest) = receiver.recv() {
                // Only the newest state matters; Discord takes five a minute.
                while let Ok(newer) = receiver.try_recv() {
                    latest = newer;
                }
                if pipe.is_none() {
                    pipe = connect(&id);
                }
                if let Some(open) = &mut pipe
                    && send(open, 1, &set_activity(latest.as_ref())).and_then(|()| receive(open)).is_err()
                {
                    // Discord closed; try again with the next change.
                    pipe = None;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
        Self { app_id, updates }
    }

    pub fn set(&self, activity: Option<Activity>) {
        let _ = self.updates.send(activity);
    }
}

fn connect(app_id: &str) -> Option<std::fs::File> {
    (0..10).find_map(|n| {
        let mut pipe = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}")).ok()?;
        send(&mut pipe, 0, &serde_json::json!({ "v": 1, "client_id": app_id })).ok()?;
        receive(&mut pipe).ok()?;
        Some(pipe)
    })
}

fn set_activity(activity: Option<&Activity>) -> serde_json::Value {
    let activity = activity.map(|activity| {
        let mut assets = serde_json::json!({ "large_text": activity.album });
        if let Some(cover) = &activity.cover {
            assets["large_image"] = cover.clone().into();
        }
        serde_json::json!({
            "type": 2,
            "details": clip(&activity.title),
            "state": clip(&format!("de {}", activity.artist)),
            "timestamps": { "start": activity.start_ms, "end": activity.end_ms },
            "assets": assets,
        })
    });
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": std::process::id(), "activity": activity },
        "nonce": format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())),
    })
}

/// Discord refuses text over 128 characters.
fn clip(text: &str) -> String {
    let text: String = text.chars().take(127).collect();
    if text.chars().count() < 2 { format!("{text}  ") } else { text }
}

/// One frame: opcode and length, little-endian, then the JSON.
fn send(pipe: &mut std::fs::File, op: u32, body: &serde_json::Value) -> std::io::Result<()> {
    let body = body.to_string();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body.as_bytes());
    pipe.write_all(&frame)
}

fn receive(pipe: &mut std::fs::File) -> std::io::Result<()> {
    let mut header = [0u8; 8];
    pipe.read_exact(&mut header)?;
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let mut body = vec![0u8; len.min(1 << 20)];
    pipe.read_exact(&mut body)?;
    // Opcode 2 is Discord closing the connection, as for a wrong ID.
    if op == 2 {
        log::info!("discord closed: {}", String::from_utf8_lossy(&body));
        return Err(std::io::ErrorKind::ConnectionAborted.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn activity_is_a_listening_status_with_times_and_cover() {
        let activity = super::Activity {
            title: "Throne".into(),
            artist: "Bring Me The Horizon".into(),
            album: "That's The Spirit".into(),
            cover: Some("https://i.scdn.co/image/x".into()),
            start_ms: 1_000,
            end_ms: 192_000,
        };
        let json = super::set_activity(Some(&activity));
        assert_eq!(json["cmd"], "SET_ACTIVITY");
        assert_eq!(json["args"]["activity"]["type"], 2);
        assert_eq!(json["args"]["activity"]["timestamps"]["end"], 192_000);
        assert_eq!(json["args"]["activity"]["assets"]["large_image"], "https://i.scdn.co/image/x");
        assert!(super::set_activity(None)["args"]["activity"].is_null());
        assert_eq!(super::clip(&"a".repeat(300)).chars().count(), 127);
    }
}
