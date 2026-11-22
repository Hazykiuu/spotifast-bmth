//! BMTH fork: a picture behind the main window and the lyrics.
//!
//! In order of preference:
//! 1. a picture of your own for the playing album, in `albuns/` beside the
//!    settings: `albuns/sempiternal.jpg` matches any album whose name
//!    contains "sempiternal" (case, accents and punctuation ignored);
//! 2. the playing album's own cover, softly blurred;
//! 3. with nothing playing, a picture beside the selected palette that shares
//!    its name: `themes/Nord.json` wears `themes/Nord.png`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Color32, Rect, TextureHandle, TextureOptions, pos2, vec2};

const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// How often the folders are looked at again, in seconds.
const RECHECK_SECONDS: f64 = 2.0;
/// Larger pictures are scaled down so the texture stays small.
const MAX_SIDE: u32 = 2560;
pub const ALBUM_FOLDER: &str = "albuns";

type Found = Option<(PathBuf, SystemTime)>;

#[derive(Default)]
pub struct Backdrop {
    key: Found,
    texture: Option<TextureHandle>,
    checked_at: Option<f64>,
}

fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn stamped(path: PathBuf) -> Found {
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    Some((path, modified))
}

/// The picture file that belongs to a palette file, if there is one.
pub fn picture_for(dir: &Path, theme_file: &str) -> Found {
    let stem = Path::new(theme_file).file_stem()?.to_str()?;
    EXTENSIONS.iter().find_map(|ext| stamped(dir.join(format!("{stem}.{ext}"))))
}

/// Lowercase letters and digits only, so "That's The Spirit" reads "thatsthespirit".
fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The longest-named picture in `dir` whose name is part of the album's name.
pub fn album_picture(dir: &Path, album: &str) -> Found {
    let album = squash(album);
    if album.is_empty() {
        return None;
    }
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| is_picture(path))
        .filter_map(|path| {
            let key = squash(path.file_stem()?.to_str()?);
            (!key.is_empty() && album.contains(&key)).then_some((key.len(), path))
        })
        .max_by_key(|(len, _)| *len)
        .and_then(|(_, path)| stamped(path))
}

impl Backdrop {
    /// The picture `find` points at, decoded once and kept until the file changes.
    pub fn texture(&mut self, ctx: &egui::Context, find: impl FnOnce() -> Found) -> Option<TextureHandle> {
        let now = ctx.input(|input| input.time);
        if self.checked_at.is_none_or(|at| now - at >= RECHECK_SECONDS) {
            self.checked_at = Some(now);
            let found = find();
            if found.is_none() {
                self.key = None;
                self.texture = None;
            } else if found != self.key {
                // A picture that fails to decode is skipped and tried again when it changes.
                self.texture = found.as_ref().and_then(|(path, _)| load(ctx, path));
                self.key = found;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(RECHECK_SECONDS));
        }
        self.texture.clone()
    }

    /// Paints the picture over `rect`, cropped to fill it, under a veil of `veil`.
    pub fn paint(texture: &TextureHandle, painter: &egui::Painter, rect: Rect, veil: Color32) {
        painter.image(texture.id(), rect, cover_uv(rect.size(), texture.size_vec2()), Color32::WHITE);
        painter.rect_filled(rect, 0.0, veil);
    }
}

/// The picture behind the window, in the order the module describes.
pub fn current(app: &mut crate::app::App, ctx: &egui::Context) -> Option<TextureHandle> {
    let now = app.now_playing();
    let album = now.as_ref().map(|now| now.album_name.clone()).unwrap_or_default();
    let albums = app.dirs.config.join(ALBUM_FOLDER);
    if let Some(own) = app.bmth_album.texture(ctx, || album_picture(&albums, &album)) {
        return Some(own);
    }
    // Same choice as the full screen lyrics, so both share one blurred texture.
    let art = now.and_then(|now| now.art_small.or(now.art_url));
    if art.is_some()
        && let Some(cover) = app.lyrics_backdrop.texture(ctx, app.backend.art(), art.as_deref())
    {
        return Some(cover.clone());
    }
    let themes = app.dirs.config.join("themes");
    let theme_file = app.settings.custom_theme.clone();
    app.bmth_backdrop
        .texture(ctx, || theme_file.as_deref().and_then(|file| picture_for(&themes, file)))
}

fn load(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let mut picture = image::open(path).ok()?;
    if picture.width().max(picture.height()) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    let rgba = picture.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(format!("bmth-backdrop-{}", path.display()), color, TextureOptions::LINEAR))
}

/// The part of a picture that fills a view of another shape without stretching.
pub fn cover_uv(view: egui::Vec2, image: egui::Vec2) -> Rect {
    let ratio = (view.x / view.y.max(1.0)) / (image.x / image.y.max(1.0));
    let size = if ratio > 1.0 { vec2(1.0, 1.0 / ratio) } else { vec2(ratio, 1.0) };
    Rect::from_center_size(pos2(0.5, 0.5), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bmth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_palette_finds_the_picture_with_its_name() {
        let dir = temp("theme");
        assert!(picture_for(&dir, "BMTH Auto.json").is_none());
        std::fs::write(dir.join("BMTH Auto.jpg"), b"x").unwrap();
        let (path, _) = picture_for(&dir, "BMTH Auto.json").unwrap();
        assert_eq!(path, dir.join("BMTH Auto.jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_album_finds_the_most_specific_picture_in_its_name() {
        let dir = temp("album");
        std::fs::write(dir.join("Spirit.png"), b"x").unwrap();
        std::fs::write(dir.join("That's the Spirit.jpg"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let (path, _) = album_picture(&dir, "That's The Spirit (Deluxe)").unwrap();
        assert_eq!(path, dir.join("That's the Spirit.jpg"));
        assert!(album_picture(&dir, "Sempiternal").is_none());
        assert!(album_picture(&dir, "").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wide_view_crops_a_square_picture_top_and_bottom() {
        let uv = cover_uv(vec2(200.0, 100.0), vec2(100.0, 100.0));
        assert!((uv.width() - 1.0).abs() < 1e-6 && (uv.height() - 0.5).abs() < 1e-6);
    }
}
