//! BMTH fork: updates from this fork's own GitHub releases, tagged
//! `bmth-<build>` with the bare `spotifast.exe` attached. The file is
//! checked against the SHA-256 GitHub reports for it, put in place of the
//! running one (which Windows lets be renamed, not overwritten), and the
//! app starts again from it.

use std::sync::Mutex;
use std::time::Duration;

use sha2::Digest;

/// This build's number; each release tag is `bmth-<number>`.
pub const BUILD: u32 = 1;

const LATEST: &str = "https://api.github.com/repos/Hazykiuu/spotifast-bmth/releases/latest";
const ASSET: &str = "spotifast.exe";
const OLD_PREFIX: &str = "spotifast-old-running-";

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub build: u32,
    pub url: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    Current,
    Found(Found),
    Installing,
    /// The new file is in place: the app should quit, and it restarts.
    Restart,
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);

pub fn state() -> State {
    STATE.lock().map(|s| s.clone()).unwrap_or(State::Idle)
}

fn set(state: State) {
    if let Ok(mut s) = STATE.lock() {
        *s = state;
    }
}

/// The newer release in GitHub's answer for the latest one, if any.
fn parse(json: &serde_json::Value) -> Option<Found> {
    let build: u32 = json.get("tag_name")?.as_str()?.strip_prefix("bmth-")?.parse().ok()?;
    let asset = json.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(ASSET))?;
    Some(Found {
        build,
        url: asset.get("browser_download_url")?.as_str()?.to_owned(),
        sha256: asset.get("digest")?.as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase(),
    })
}

fn client(proxy: Result<crate::settings::ProxyConfig, String>) -> Result<reqwest::blocking::Client, String> {
    crate::http::blocking_builder(&proxy?)?.timeout(Duration::from_secs(600)).build().map_err(|e| e.to_string())
}

/// Asks GitHub for the latest release, on a thread of its own.
pub fn check(proxy: Result<crate::settings::ProxyConfig, String>, wake: impl Fn() + Send + 'static) {
    set(State::Checking);
    std::thread::spawn(move || {
        let result = (|| {
            let json: serde_json::Value = client(proxy)?.get(LATEST).send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.to_string())?;
            Ok::<_, String>(parse(&json).filter(|found| found.build > BUILD))
        })();
        set(match result {
            Ok(Some(found)) => State::Found(found),
            Ok(None) => State::Current,
            Err(error) => State::Failed(error),
        });
        wake();
    });
}

/// Downloads `found`, checks it and swaps it in, on a thread of its own.
pub fn install(found: Found, proxy: Result<crate::settings::ProxyConfig, String>, wake: impl Fn() + Send + 'static) {
    set(State::Installing);
    std::thread::spawn(move || {
        let result = (|| {
            let bytes = client(proxy)?.get(&found.url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| e.to_string())?;
            if format!("{:x}", sha2::Sha256::digest(&bytes)) != found.sha256 {
                return Err("o arquivo baixado não confere com o do GitHub".to_owned());
            }
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let fresh = exe.with_extension("new");
            std::fs::write(&fresh, &bytes).map_err(|e| e.to_string())?;
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let old = exe.with_file_name(format!("{OLD_PREFIX}{stamp}.exe"));
            std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
            if let Err(error) = std::fs::rename(&fresh, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(error.to_string());
            }
            restart_after_exit(&exe);
            Ok(())
        })();
        set(match result {
            Ok(()) => State::Restart,
            Err(error) => State::Failed(error),
        });
        wake();
    });
}

/// Starts `exe` two seconds from now, once this copy has quit: started at
/// once, the single-instance check would hand it back to this one.
fn restart_after_exit(exe: &std::path::Path) {
    let mut command = std::process::Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // raw_arg: arg() would escape the quotes as \", which cmd does not read.
        command.raw_arg(format!("/C \"ping -n 4 127.0.0.1 >NUL & start \"\" \"{}\"\"", exe.display()));
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = command.spawn();
}

/// Deletes the copies earlier updates set aside; one still running stays.
pub fn clean_old() {
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.to_owned())) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(OLD_PREFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_release_names_its_build_file_and_hash() {
        let json = serde_json::json!({
            "tag_name": "bmth-7",
            "assets": [
                { "name": "Spotifast-BMTH-amigo.zip", "browser_download_url": "https://x/zip", "digest": "sha256:00" },
                { "name": "spotifast.exe", "browser_download_url": "https://x/exe", "digest": "sha256:ABCD" }
            ]
        });
        let found = super::parse(&json).unwrap();
        assert_eq!((found.build, found.url.as_str(), found.sha256.as_str()), (7, "https://x/exe", "abcd"));
        assert!(super::parse(&serde_json::json!({ "tag_name": "v0.18.0", "assets": [] })).is_none());
        let no_digest = serde_json::json!({ "tag_name": "bmth-8", "assets": [{ "name": "spotifast.exe", "browser_download_url": "u" }] });
        assert!(super::parse(&no_digest).is_none());
    }
}
