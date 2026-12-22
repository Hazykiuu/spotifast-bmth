//! The words of the playing track, in a side panel that follows the song.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, Sense, UiBuilder, pos2, vec2};

use crate::app::App;
use crate::i18n::{gettext, pgettext};
use crate::model::{Action, Loadable};
use crate::theme::{self, Icon};

use super::widgets;

const LINE_SIZE: f32 = 19.0;
const LINE_GAP: f32 = 10.0;
/// The gap between lines in full screen, wider than the panel's.
const FULLSCREEN_LINE_GAP: f32 = 27.0;
/// Where the line being sung sits, as a fraction of the visible lyrics from
/// the top: high up, so the lines to come fill most of the view.
const SUNG_LINE_AT: f32 = 0.2;

/// How much bigger the line being sung is in full screen.
const SUNG_LINE_GROWTH: f32 = 1.15;

/// How far the top of a `line_height` row sits from the top of the view when
/// it is scrolled to where a sung line sits. A row too tall to rise that far
/// sits at the top instead.
fn above_sung_line(viewport: f32, line_height: f32) -> f32 {
    (viewport * SUNG_LINE_AT - line_height / 2.0).max(0.0)
}

/// Scrolls so the middle of `line` sits `SUNG_LINE_AT` of the way down the
/// visible lyrics.
fn show_sung_line(ui: &egui::Ui, line: Rect, animation: Option<egui::style::ScrollAnimation>) {
    let above = above_sung_line(ui.clip_rect().height(), line.height());
    let target = Rect::from_min_max(pos2(line.left(), line.top() - above), line.max);
    match animation {
        Some(animation) => ui.scroll_to_rect_animation(target, Some(Align::Min), animation),
        None => ui.scroll_to_rect(target, Some(Align::Min)),
    }
}

/// The empty room to leave past the last line so the line being sung can
/// rise to where a sung line sits. `content_below` runs from that line's
/// centre to the last line's bottom plus the gap after it: once it already
/// reaches that far, no room is needed, and none is needed when no line is
/// being sung. A row too tall to rise to that position uses the same clamped
/// target as `show_sung_line`.
fn room_after_sung_line(viewport: f32, line_height: f32, content_below: Option<f32>) -> f32 {
    content_below.map_or(0.0, |below| {
        (viewport - above_sung_line(viewport, line_height) - line_height / 2.0 - below).max(0.0)
    })
}

/// The room from the sung line's centre to the last line's bottom, plus the
/// gap the drawing loop leaves after the last line.
fn content_below_sung_line(
    sung_center: Option<f32>,
    last_bottom: f32,
    trailing_gap: f32,
) -> Option<f32> {
    sung_center.map(|center| (last_bottom - center).max(0.0) + trailing_gap)
}

/// The room to leave past the last lyric line. Timed words leave only what
/// the sung line still needs to rise; words without timing have no line to
/// raise, so they keep just this small floor.
const UNSYNCED_END_ROOM: f32 = 60.0;

fn end_room(viewport: f32, synced: bool, line_height: f32, content_below: Option<f32>) -> f32 {
    if synced {
        room_after_sung_line(viewport, line_height, content_below)
    } else {
        UNSYNCED_END_ROOM
    }
}

/// How long a line takes to light up or fade.
const LIGHT_UP_SECONDS: f32 = 0.22;

/// BMTH fork: a soft accent band with a bar at its left edge behind the sung line.
fn sung_line_glow(line: Rect, accent: Color32, lit: f32) -> egui::Shape {
    let band = line.expand2(vec2(8.0, 4.0));
    let bar = Rect::from_min_size(band.min, vec2(3.0, band.height()));
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(band, 6.0, accent.gamma_multiply(0.07 * lit)),
        egui::Shape::rect_filled(bar, 1.5, accent.gamma_multiply(lit)),
    ])
}

/// BMTH fork: `[` and `]` move this song's lyrics 100 ms earlier or later
/// while they are shown and nothing is being typed; `\` puts them back.
fn bmth_offset_keys(app: &mut App, ctx: &egui::Context) {
    if app.dialog.is_some() || ctx.text_edit_focused() {
        return;
    }
    let step = ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::CloseBracket) {
            Some(100)
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::OpenBracket) {
            Some(-100)
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Backslash) {
            Some(0)
        } else {
            None
        }
    });
    let Some(step) = step else { return };
    let Some(uri) = app.lyrics_uri.clone() else { return };
    let offset = bump_song_offset(&mut app.settings.bmth_lyrics_offsets, uri, step);
    let text = format!("Letra desta música: {offset:+} ms ([ atrasa, ] adianta, \\ zera)");
    app.mark_settings_dirty();
    app.toast(text);
}

/// BMTH fork: moves one song's offset by `step` ms (0 resets it), within
/// ±5 s. A song back at 0 leaves the map, so it only holds adjusted songs.
fn bump_song_offset(offsets: &mut std::collections::BTreeMap<String, i32>, uri: String, step: i32) -> i32 {
    let offset = if step == 0 { 0 } else { (offsets.get(&uri).copied().unwrap_or(0) + step).clamp(-5_000, 5_000) };
    if offset == 0 {
        offsets.remove(&uri);
    } else {
        offsets.insert(uri, offset);
    }
    offset
}

/// BMTH fork: the colour the sung words fill with. A loved band keeps its
/// theme's accent; anyone else sings in a light shade of their cover.
fn lyric_accent(app: &App, ctx: &egui::Context) -> Color32 {
    eased(ctx, "lyric-accent", raw_accent(app))
}

fn raw_accent(app: &App) -> Color32 {
    let artist = app.now_playing().and_then(|now| now.artists.first().map(|artist| artist.name.clone())).unwrap_or_default();
    match app.now_playing_tint() {
        Some(tint) if !theme::is_loved(&artist) => blend(tint, Color32::WHITE, 0.35),
        _ => app.palette.accent,
    }
}

/// BMTH fork: the global lyrics offset plus this song's own one, in ms.
fn bmth_offset(app: &App) -> i32 {
    let song = app.lyrics_uri.as_ref().and_then(|uri| app.settings.bmth_lyrics_offsets.get(uri)).copied().unwrap_or(0);
    app.settings.bmth_lyrics_offset_ms.saturating_add(song)
}

/// BMTH fork: the playing position moved by the lyrics offset, the clock the
/// lines are picked by.
fn bmth_position(app: &App, position_ms: u32) -> u32 {
    position_ms.saturating_add_signed(bmth_offset(app))
}

/// Roughly how long a line takes to sing: a third of a second a word, plus a
/// breath. A line usually ends well before the next one starts.
fn sung_ms(text: &str) -> u32 {
    let words = text.split_whitespace().count().max(1) as u32;
    words * 330 + 400
}

/// When the voice is done with `line`: at a singing pace, or later when its
/// last word is known to start later.
fn sung_end(line: &crate::lyrics::Line) -> Option<u32> {
    let paced = line.at_ms?.saturating_add(sung_ms(&line.text));
    Some(line.word_ms.last().map_or(paced, |last| paced.max(last.saturating_add(700))))
}

/// BMTH fork: how far the voice is through line `index`, from 0 to 1. Lines
/// carry no word timing, so the fill runs at a singing pace and stops at the
/// next line, whichever comes first.
fn line_progress(lyrics: &crate::lyrics::Lyrics, index: usize, position_ms: u32) -> Option<f32> {
    let line = lyrics.lines.get(index)?;
    let start = line.at_ms?;
    let next = lyrics
        .lines
        .get(index + 1)
        .and_then(|line| line.at_ms)
        .filter(|end| *end > start)
        .unwrap_or(u32::MAX);
    let end = next.min(sung_end(line)?);
    if let Some(progress) = word_progress(line, end, position_ms) {
        return Some(progress);
    }
    Some((position_ms.saturating_sub(start) as f32 / (end - start) as f32).clamp(0.0, 1.0))
}

/// BMTH fork: progress through a line whose words carry their own start
/// times, measured in characters so it matches the width the fill covers.
fn word_progress(line: &crate::lyrics::Line, end: u32, position_ms: u32) -> Option<f32> {
    let words: Vec<&str> = line.text.split_whitespace().collect();
    if words.len() != line.word_ms.len() || words.is_empty() {
        return None;
    }
    let total: usize = words.iter().map(|w| w.chars().count() + 1).sum();
    let mut done = 0usize;
    for (index, word) in words.iter().enumerate() {
        let from = line.word_ms[index];
        let to = line.word_ms.get(index + 1).copied().unwrap_or(end).max(from + 1);
        let len = word.chars().count() + 1;
        if position_ms < to {
            let within = (position_ms.saturating_sub(from) as f32 / (to - from) as f32).clamp(0.0, 1.0);
            return Some((done as f32 + within * len as f32) / total as f32);
        }
        done += len;
    }
    Some(1.0)
}

/// BMTH fork: while the band plays between two lines, how far through the
/// gap the song is. Only gaps of three seconds or more count.
fn interlude(lyrics: &crate::lyrics::Lyrics, index: usize, position_ms: u32) -> Option<f32> {
    let line = lyrics.lines.get(index)?;
    let sung_end = sung_end(line)?;
    let next = lyrics.lines.get(index + 1)?.at_ms?;
    (next > sung_end + 3000 && position_ms >= sung_end && position_ms < next)
        .then(|| (position_ms - sung_end) as f32 / (next - sung_end) as f32)
}

/// BMTH fork: a line's reading, such as romaji, in small quiet text below
/// it, then its background vocals in italics.
fn reading(ui: &mut egui::Ui, line: &crate::lyrics::Line, size: f32, color: Color32) {
    if let Some(sub) = &line.sub {
        ui.add_space(-4.0);
        ui.add(egui::Label::new(egui::RichText::new(sub).size(size).color(color.gamma_multiply(0.7))));
    }
    if let Some(translation) = &line.translation {
        ui.add_space(-4.0);
        ui.add(egui::Label::new(egui::RichText::new(translation).size(size).color(color.gamma_multiply(0.8))));
    }
    if let Some(background) = &line.background {
        ui.add_space(-4.0);
        ui.add(egui::Label::new(
            egui::RichText::new(format!("({background})")).size(size).italics().color(color.gamma_multiply(0.6)),
        ));
    }
}

/// The gap after line `index`: it opens smoothly into a row of interlude
/// dots while the band plays after the sung line.
#[allow(clippy::too_many_arguments)]
fn interlude_space(
    ui: &mut egui::Ui,
    lyrics: &crate::lyrics::Lyrics,
    index: usize,
    is_active: bool,
    position_ms: u32,
    left: f32,
    color: Color32,
    gap: f32,
) {
    let playing = if is_active { interlude(lyrics, index, position_ms) } else { None };
    let open = ui.ctx().animate_bool_with_time(
        egui::Id::unique("lyric-interlude").with(index),
        playing.is_some(),
        crate::motion::seconds(ui.ctx(), LIGHT_UP_SECONDS),
    );
    let extra = 22.0 * open;
    let top = ui.cursor().top();
    ui.add_space(gap + extra);
    if open > 0.01 {
        let at = egui::pos2(left, top + (gap + extra) * 0.5);
        interlude_dots(ui, at, playing.unwrap_or(1.0), color.gamma_multiply(open));
    }
}

/// Three dots that breathe and light up one by one through an interlude.
fn interlude_dots(ui: &egui::Ui, at: egui::Pos2, progress: f32, color: Color32) {
    let time = ui.input(|input| input.time) as f32;
    for dot in 0..3 {
        let lit = ((progress * 3.0 - dot as f32).clamp(0.0, 1.0)) * 0.75 + 0.25;
        let breath = 1.0 + 0.18 * (time * 2.4 + dot as f32 * 0.6).sin();
        ui.painter().circle_filled(at + vec2(dot as f32 * 16.0, 0.0), 3.5 * breath, color.gamma_multiply(lit));
    }
}

/// Repaints `galley` in `color` over its first `progress` of text, row by
/// row, the way a karaoke line fills.
fn karaoke_fill(ui: &egui::Ui, galley: &std::sync::Arc<egui::Galley>, origin: egui::Pos2, progress: f32, color: Color32) {
    let total: f32 = galley.rows.iter().map(|row| row.rect().width()).sum();
    let mut left = total * progress;
    for row in &galley.rows {
        if left <= 0.0 {
            break;
        }
        let row_rect = row.rect().translate(origin.to_vec2());
        let take = left.min(row_rect.width());
        left -= row_rect.width();
        let clip = Rect::from_min_size(row_rect.min, vec2(take, row_rect.height()));
        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).galley_with_override_text_color(origin, galley.clone(), color);
        // A soft leading edge, so the fill glides instead of cutting.
        if take < row_rect.width() {
            let edge = Rect::from_min_size(clip.right_top(), vec2(18.0, row_rect.height()));
            ui.painter().with_clip_rect(edge.intersect(ui.clip_rect())).galley_with_override_text_color(origin, galley.clone(), color.gamma_multiply(0.45));
        }
    }
    if progress < 1.0 {
        sung_word(ui, galley, origin, total * progress, color);
    }
}

/// BMTH fork: the word the fill is going through rises a little and glows,
/// most at its middle, settling back as the fill leaves it.
fn sung_word(ui: &egui::Ui, galley: &std::sync::Arc<egui::Galley>, origin: egui::Pos2, filled: f32, color: Color32) {
    let Some((word, fraction)) = word_at(galley, filled) else {
        return;
    };
    let word = word.translate(origin.to_vec2());
    let lift = 3.0 * (std::f32::consts::PI * fraction).sin();
    let clip = word.expand2(vec2(2.0, 6.0)).intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(clip);
    for nudge in [vec2(-1.5, 0.0), vec2(1.5, 0.0), vec2(0.0, -1.5), vec2(0.0, 1.5)] {
        painter.galley_with_override_text_color(origin + nudge - vec2(0.0, lift), galley.clone(), color.gamma_multiply(0.18));
    }
    painter.galley_with_override_text_color(origin - vec2(0.0, lift), galley.clone(), blend(color, Color32::WHITE, 0.35));
}

/// The word holding the point `filled` along the rows read one after
/// another, as its box in the galley, and how far through it that point is.
fn word_at(galley: &egui::Galley, filled: f32) -> Option<(Rect, f32)> {
    let mut before = 0.0;
    for row in &galley.rows {
        let row_rect = row.rect();
        if filled > before + row_rect.width() {
            before += row_rect.width();
            continue;
        }
        // Glyphs sit relative to their row.
        let x = filled - before;
        let glyphs = &row.glyphs;
        let at = glyphs.iter().position(|glyph| glyph.pos.x + glyph.advance_width >= x)?;
        if glyphs[at].chr.is_whitespace() {
            return None;
        }
        let start = glyphs[..at].iter().rposition(|glyph| glyph.chr.is_whitespace()).map_or(0, |space| space + 1);
        let end = glyphs[at..].iter().position(|glyph| glyph.chr.is_whitespace()).map_or(glyphs.len(), |space| at + space);
        let left = glyphs[start].pos.x;
        let right = glyphs[end - 1].pos.x + glyphs[end - 1].advance_width;
        let word = Rect::from_min_max(pos2(row_rect.left() + left, row_rect.top()), pos2(row_rect.left() + right, row_rect.bottom()));
        return Some((word, ((x - left) / (right - left).max(1.0)).clamp(0.0, 1.0)));
    }
    None
}

/// BMTH fork: `target` reached over a second instead of at once, so a new
/// song's colours flow in rather than jump.
fn eased(ctx: &egui::Context, id: impl std::hash::Hash + std::fmt::Debug, target: Color32) -> Color32 {
    let [r, g, b, a] = target.to_srgba_unmultiplied();
    let id = egui::Id::unique(("bmth-eased", id));
    let seconds = crate::motion::seconds(ctx, 1.0);
    let channel = |axis: u8, value: u8| ctx.animate_value_with_time(id.with(axis), f32::from(value), seconds).round() as u8;
    Color32::from_rgba_unmultiplied(channel(0, r), channel(1, g), channel(2, b), a)
}

fn blend(from: egui::Color32, to: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    egui::Color32::from(egui::Rgba::from(from) * (1.0 - t) + egui::Rgba::from(to) * t)
}

/// What a line `grown` times its quiet size is drawn from: the size its
/// letters are laid out at, as a multiple of the quiet size, and how far
/// that picture is then scaled. Letters are only ever drawn at the quiet
/// and the sung size. The font atlas keeps every letter at every size it
/// was asked for until it is full, so a line growing through a size of its
/// own each frame fills it with letters used once, up to a gigabyte (#954).
fn drawn_from(grown: f32) -> (f32, f32) {
    if grown < (1.0 + SUNG_LINE_GROWTH) / 2.0 {
        (1.0, grown)
    } else {
        (SUNG_LINE_GROWTH, grown / SUNG_LINE_GROWTH)
    }
}

/// `galley` drawn `scale` times as large, from the letters it already has
/// in the font atlas.
fn scaled(galley: std::sync::Arc<egui::Galley>, scale: f32) -> std::sync::Arc<egui::Galley> {
    if scale == 1.0 {
        return galley;
    }
    let mut shape = egui::epaint::TextShape::new(pos2(0.0, 0.0), galley, Color32::TRANSPARENT);
    shape.transform(egui::emath::TSTransform::from_scaling(scale));
    // That scales the rows and their letters, and leaves each glyph where
    // and as large as it was laid out. The emoji plugin paints its pictures
    // from the glyphs, so they go along.
    for placed in &mut std::sync::Arc::make_mut(&mut shape.galley).rows {
        for glyph in &mut std::sync::Arc::make_mut(&mut placed.row).glyphs {
            glyph.pos *= scale;
            glyph.advance_width *= scale;
            glyph.line_height *= scale;
            glyph.font_ascent *= scale;
            glyph.font_height *= scale;
            glyph.font_face_ascent *= scale;
            glyph.font_face_height *= scale;
            glyph.uv_rect.offset *= scale;
            glyph.uv_rect.size *= scale;
        }
    }
    shape.galley
}

/// BMTH fork: in full screen, G turns show mode on and off and E starts
/// timing the lyrics by hand: Enter marks where each line starts and
/// Backspace takes the last mark back. Esc gives up (in `keys.rs`).
fn bmth_fullscreen_keys(app: &mut App, ctx: &egui::Context) {
    let Some(now) = app.now_playing() else { return };
    // A timing belongs to its song; another song ends it.
    if app.bmth_sync_edit.as_ref().is_some_and(|edit| edit.uri != now.uri) {
        app.bmth_sync_edit = None;
    }
    if app.dialog.is_some() || ctx.text_edit_focused() {
        return;
    }
    let editing = app.bmth_sync_edit.is_some();
    // The marks are kept in the clock the view picks its lines by.
    let position_ms = bmth_position(app, now.position_ms);
    let (show, start, enter, back) = ctx.input_mut(|input| {
        (
            input.consume_key(egui::Modifiers::NONE, egui::Key::G),
            !editing && input.consume_key(egui::Modifiers::NONE, egui::Key::E),
            editing && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
            editing && input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace),
        )
    });
    if show && matches!(&app.lyrics, Loadable::Loaded(Some(lyrics)) if lyrics.synced) {
        app.bmth_show_mode = !app.bmth_show_mode;
    }
    if start {
        start_sync_edit(app);
    }
    if let Some(edit) = &mut app.bmth_sync_edit {
        if back {
            edit.undo();
        }
        if enter && edit.stamp(position_ms) {
            finish_sync_edit(app);
        }
    }
}

fn start_sync_edit(app: &mut App) {
    let (Some(uri), Loadable::Loaded(Some(lyrics))) = (app.lyrics_uri.clone(), &app.lyrics) else {
        app.toast("Espere a letra carregar para sincronizar.");
        return;
    };
    if crate::sync_edit::file_for(&app.dirs.config, &uri).is_none() {
        app.toast("Só dá para sincronizar músicas do Spotify.");
        return;
    }
    match crate::sync_edit::SyncEdit::new(uri, lyrics) {
        Some(edit) => {
            app.bmth_sync_edit = Some(edit);
            app.actions.push(Action::Seek(0));
            app.toast("Sincronia: Enter quando cada linha começar, Backspace desfaz, Esc cancela.");
        }
        None => app.toast("Esta letra não tem linhas para sincronizar."),
    }
}

/// Saves a finished timing and loads the lyrics again, now from it.
fn finish_sync_edit(app: &mut App) {
    let Some(edit) = app.bmth_sync_edit.take() else { return };
    let Some(path) = crate::sync_edit::file_for(&app.dirs.config, &edit.uri) else { return };
    let saved = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, edit.lrc()));
    match saved {
        Ok(()) => {
            app.toast("Sincronia salva: ela vem antes de qualquer outra fonte.");
            app.lyrics = Loadable::NotLoaded;
            app.actions.push(Action::RetryLyrics);
        }
        Err(error) => app.toast_error(format!("Não deu para salvar a sincronia: {error}")),
    }
}

/// BMTH fork: one line large in the middle of `rect`, the one before faint
/// above it and the one after small below, for show mode and for timing.
/// `fill` runs the karaoke fill over the large line; `dots` puts the
/// interlude dots in its place.
#[allow(clippy::too_many_arguments)]
fn stage(
    ui: &egui::Ui,
    rect: Rect,
    key: usize,
    before: Option<&str>,
    now: &str,
    under: Option<&str>,
    after: Option<&str>,
    font: &dyn Fn(f32) -> egui::FontId,
    color: Color32,
    accent: Color32,
    fill: Option<f32>,
    dots: Option<f32>,
) {
    let big = (rect.width() * 0.085).clamp(40.0, 80.0);
    let small = (big * 0.45).round();
    let wrap = rect.width() * 0.92;
    let painter = ui.painter().with_clip_rect(rect);
    let layout = |text: &str, size: f32, color: Color32| crate::bidi::layout(&painter, text, font(size), color, wrap, usize::MAX, None);
    // A new line rises into place and fades in.
    let id = egui::Id::unique("bmth-stage");
    let time = ui.input(|input| input.time);
    let since = ui.ctx().data_mut(|data| {
        let entry = data.get_temp_mut_or_insert_with(id, || (key, time));
        if entry.0 != key {
            *entry = (key, time);
        }
        time - entry.1
    });
    let t = (since as f32 / crate::motion::seconds(ui.ctx(), 0.35).max(0.001)).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    let rise = vec2(0.0, 28.0 * (1.0 - ease));
    let center = rect.center();
    let main = layout(now, big, color.gamma_multiply(ease));
    let under = under.map(|text| layout(text, small, color.gamma_multiply(0.7 * ease)));
    let tall = main.size().y + under.as_ref().map_or(0.0, |g| g.size().y + 6.0);
    let top = center.y - tall / 2.0;
    let origin = pos2(center.x - main.size().x / 2.0, top) + rise;
    match dots {
        Some(progress) => {
            for dot in 0..3 {
                let lit = (progress * 3.0 - dot as f32).clamp(0.0, 1.0) * 0.75 + 0.25;
                let breath = 1.0 + 0.18 * (time as f32 * 2.4 + dot as f32 * 0.6).sin();
                painter.circle_filled(pos2(center.x + (dot as f32 - 1.0) * big * 0.6, center.y), big * 0.14 * breath, accent.gamma_multiply(lit));
            }
        }
        None => {
            painter.galley(origin, main.clone(), color);
            if let Some(progress) = fill {
                karaoke_fill(ui, &main, origin, progress, accent);
            }
            if let Some(under) = &under {
                painter.galley(pos2(center.x - under.size().x / 2.0, origin.y + main.size().y + 6.0), under.clone(), color);
            }
        }
    }
    if let Some(text) = before {
        let galley = layout(text, small, color.gamma_multiply(0.35));
        painter.galley(pos2(center.x - galley.size().x / 2.0, top - galley.size().y - big * 0.6), galley, color);
    }
    if let Some(text) = after {
        let galley = layout(text, small, color.gamma_multiply(0.6));
        painter.galley(pos2(center.x - galley.size().x / 2.0, top + tall + big * 0.6), galley, color);
    }
}

/// BMTH fork: show mode, the sung line alone and large.
fn show_mode(ui: &mut egui::Ui, lyrics: &crate::lyrics::Lyrics, active: Option<usize>, position_ms: u32, font: &dyn Fn(f32) -> egui::FontId, accent: Color32) {
    let rect = ui.available_rect_before_wrap();
    // A click on the words must not reach the backdrop's switch.
    ui.allocate_rect(rect, Sense::click());
    let text = |index: usize| lyrics.lines.get(index).map(|line| if line.text.is_empty() { "\u{266a}" } else { line.text.as_str() });
    let (now, under) = match active.and_then(|index| lyrics.lines.get(index)) {
        Some(line) if !line.text.is_empty() => (line.text.as_str(), line.translation.as_deref().or(line.sub.as_deref())),
        _ => ("\u{266a}", None),
    };
    let next = active.map_or(0, |index| index + 1);
    let dots = active.and_then(|index| interlude(lyrics, index, position_ms));
    let fill = active.and_then(|index| line_progress(lyrics, index, position_ms));
    let before = active.and_then(|index| index.checked_sub(1)).and_then(text);
    stage(ui, rect, active.map_or(usize::MAX, |index| index), before, now, under, text(next), font, Color32::WHITE, accent, fill, dots);
}

/// BMTH fork: timing by hand, the line the next Enter starts in the middle.
fn sync_edit_view(ui: &mut egui::Ui, edit: &crate::sync_edit::SyncEdit, font: &dyn Fn(f32) -> egui::FontId, accent: Color32) {
    let rect = ui.available_rect_before_wrap();
    // A click on the words must not reach the backdrop's switch.
    ui.allocate_rect(rect, Sense::click());
    let at = edit.stamps.len();
    let before = at.checked_sub(1).map(|index| edit.lines[index].as_str());
    let now = edit.next().unwrap_or("");
    let hint = format!("Linha {} de {} · Enter marca · Backspace desfaz · Esc cancela", at + 1, edit.lines.len());
    stage(ui, rect, at, before, now, None, edit.lines.get(at + 1).map(String::as_str), font, Color32::WHITE, accent, None, None);
    let hint_galley = ui.painter().layout_no_wrap(hint, theme::regular(14.0), Color32::from_gray(200));
    ui.painter().galley(pos2(rect.center().x - hint_galley.size().x / 2.0, rect.bottom() - 40.0), hint_galley, Color32::WHITE);
}

pub fn side_panel(app: &mut App, ui: &mut egui::Ui) {
    bmth_offset_keys(app, ui.ctx());
    let mut palette = app.palette;
    palette.accent = lyric_accent(app, ui.ctx());
    let fit = super::yielding_panel(
        ui,
        "lyrics-panel",
        theme::SIDE_PANEL_MIN_WIDTH..=640.0,
        app.settings.lyrics_width,
        ui.available_width() - super::topbar::least_width(ui.ctx()),
    );
    let panel = egui::Panel::right("lyrics-panel")
        .resizable(true)
        .default_size(app.settings.lyrics_width)
        .size_range(fit.range.clone())
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::symmetric(12, 12)),
        );
    let response = panel.show(ui, |ui| {
        if let Some(texture) = super::backdrop::current(app, ui.ctx()) {
            let rect = ui.max_rect().expand(12.0);
            super::backdrop::Backdrop::paint(&texture, &ui.painter().with_clip_rect(rect), rect, palette.panel.gamma_multiply(0.7));
        }
        let window_controls = super::window_controls_reservation(
            ui.ctx(),
            app.show_queue_panel,
            app.show_lyrics_panel,
            ui.available_width(),
        );
        ui.add_space(window_controls.lyrics_top);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::text(
                ui,
                gettext(app.locale, "Lyrics"),
                theme::bold(18.0),
                palette.text,
            );
            // BMTH fork: which service the words came from.
            if let Loadable::Loaded(Some(lyrics)) = &app.lyrics
                && !lyrics.source.is_empty()
            {
                theme::text(ui, lyrics.source, theme::regular(11.0), palette.secondary);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(
                    ui,
                    Icon::X,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(app.locale, "Close"),
                )
                .clicked()
                {
                    app.actions.push(Action::ToggleLyricsPanel);
                }
                if theme::icon_button(
                    ui,
                    Icon::Expand,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(app.locale, "Full screen lyrics"),
                )
                .clicked()
                {
                    app.actions.push(Action::SetLyricsFullscreen(true));
                }
                let loaded = matches!(&app.lyrics, Loadable::Loaded(Some(_)));
                if loaded
                    && !app.lyrics_following
                    && theme::pill_button(
                        ui,
                        &palette,
                        &pgettext(app.locale, "lyrics", "Follow"),
                        false,
                    )
                    .clicked()
                {
                    app.lyrics_following = true;
                    app.lyrics_line_shown = None;
                }
            });
        });
        ui.add_space(8.0);
        contents(app, ui);
    });
    let current_width = response.response.rect.width();
    if (app.settings.lyrics_width - current_width).abs() > 1.0
        && super::panel_width_chosen(ui, "lyrics-panel", &fit)
    {
        app.settings.lyrics_width = current_width;
        app.actions.push(Action::SettingsChanged);
    }
}

fn contents(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let Some(now) = app.now_playing() else {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Mic,
            &gettext(app.locale, "Nothing playing"),
            &gettext(app.locale, "Play a song to see its lyrics."),
        );
        return;
    };
    let lyrics = match &app.lyrics {
        Loadable::NotLoaded | Loadable::Loading => {
            if !app.network_reachable {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::WifiOff,
                    &gettext(app.locale, "You're offline"),
                    &gettext(
                        app.locale,
                        "Spotifast will reconnect automatically when your connection returns.",
                    ),
                );
            } else {
                widgets::loading_row(ui, &palette, app.locale);
            }
            return;
        }
        Loadable::Failed(error) => {
            if !app.network_reachable {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::WifiOff,
                    &gettext(app.locale, "You're offline"),
                    &gettext(
                        app.locale,
                        "Spotifast will reconnect automatically when your connection returns.",
                    ),
                );
                return;
            }
            let message = gettext(
                app.locale,
                // Translators: Keep {error} unchanged. It is the original failure detail.
                "Couldn't fetch the lyrics: {error}",
            )
            .replace("{error}", error);
            ui.add_space(8.0);
            theme::text(ui, message, theme::regular(13.0), palette.secondary);
            ui.add_space(8.0);
            if theme::pill_button(ui, &palette, &gettext(app.locale, "Try again"), false).clicked()
            {
                app.request_lyrics();
            }
            return;
        }
        Loadable::Loaded(None) => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Mic,
                &gettext(app.locale, "No lyrics"),
                &gettext(app.locale, "No lyrics found for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) if lyrics.instrumental => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Music,
                &gettext(app.locale, "Instrumental"),
                &gettext(app.locale, "No timed lyrics for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) => lyrics.clone(),
    };

    let offset = bmth_offset(app);
    let position_ms = bmth_position(app, now.position_ms);
    let active = lyrics.active_line(position_ms);
    let follow = app.lyrics_following && app.lyrics_line_shown != Some(active);
    // The line being sung is bold and in the accent colour; every other
    // line is quiet, regular text, the same before and after it has been
    // sung. A line takes 220 ms to light up or fade, as in omarchy-lyrics.
    let quiet = palette.text.gamma_multiply(0.45);
    let scroll = crate::autoscroll::show(
        ui,
        "lyrics-scroll",
        egui::ScrollArea::vertical().auto_shrink([false, false]),
        egui::Vec2b::new(false, true),
        |ui| {
            // Before the first line there is nothing to highlight, so the
            // panel sits at the top rather than wherever it was left.
            if follow && lyrics.synced && active.is_none() {
                let top = ui.cursor().min;
                ui.scroll_to_rect(
                    egui::Rect::from_min_size(top, egui::vec2(1.0, 1.0)),
                    Some(Align::Min),
                );
            }
            ui.add_space(12.0);
            // Where the line being sung and the last line end, for the room
            // the last line needs below it.
            let mut sung_center = None;
            let mut sung_height = 0.0;
            let mut last_bottom = 0.0;
            for (index, line) in lyrics.lines.iter().enumerate() {
                let is_active = active == Some(index);
                let lit = ui.ctx().animate_bool_with_time(
                    egui::Id::unique("lyric-line").with(index),
                    is_active,
                    crate::motion::seconds(ui.ctx(), LIGHT_UP_SECONDS),
                );
                // BMTH fork: lines fade with their distance from the sung one,
                // so the words around it read first.
                let distance = active.map_or(3, |a| a.abs_diff(index)) as f32;
                let near = palette.text.gamma_multiply((0.62 - 0.1 * distance).max(0.22));
                // The sung line starts as a dim accent and fills with the full
                // accent as the song moves through it.
                let color = blend(
                    if lyrics.synced { near } else { quiet },
                    palette.accent.gamma_multiply(0.35),
                    lit,
                );
                let glow = ui.painter().add(egui::Shape::Noop);
                let font = theme::lyric_for(LINE_SIZE, now.artists.first().map_or("", |artist| artist.name.as_str()));
                let progress = if is_active && lyrics.synced {
                    line_progress(&lyrics, index, position_ms)
                } else {
                    None
                };
                // A timed line with no words is the band playing on.
                let text = if line.text.is_empty() && lyrics.synced {
                    "\u{266a}"
                } else {
                    line.text.as_str()
                };
                let sense = if lyrics.synced {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                // BMTH fork: a duet's other voice sings from the right.
                let side = if line.opposite { Align::Max } else { Align::Min };
                let response = ui.with_layout(Layout::top_down(side), |ui| if crate::bidi::is_rtl(text) {
                    let galley = crate::bidi::layout(
                        ui.painter(),
                        text,
                        font,
                        color,
                        ui.available_width(),
                        usize::MAX,
                        None,
                    );
                    ui.add(egui::Label::new(galley).sense(sense))
                } else {
                    let galley = ui.painter().layout(text.to_owned(), font, color, ui.available_width());
                    let response = ui.add(egui::Label::new(galley.clone()).sense(sense));
                    if let Some(progress) = progress {
                        karaoke_fill(ui, &galley, response.rect.min, progress, palette.accent);
                    }
                    response
                }).inner;
                crate::autoscroll::row(ui, &response);
                let rect = response.rect;
                if lit > 0.01 {
                    ui.painter().set(glow, sung_line_glow(rect, palette.accent, lit));
                }
                if is_active {
                    sung_center = Some(rect.center().y);
                    sung_height = rect.height();
                }
                if lyrics.synced
                    && response.clicked()
                    && let Some(at_ms) = line.at_ms
                {
                    app.actions.push(Action::Seek(at_ms.saturating_add_signed(offset.saturating_neg())));
                    app.lyrics_following = true;
                }
                if is_active && follow {
                    show_sung_line(ui, rect, None);
                }
                reading(ui, line, LINE_SIZE * 0.62, color);
                // BMTH fork: the reading under the line is part of the last line.
                last_bottom = ui.min_rect().bottom();
                interlude_space(ui, &lyrics, index, is_active, position_ms, rect.left() + 6.0, palette.accent, LINE_GAP);
            }
            // Words without timing can only be followed by the clock: sit
            // at the part of the text the song is probably at.
            if app.lyrics_following && !lyrics.synced && now.duration_ms > 0 {
                let fraction =
                    (f64::from(now.position_ms) / f64::from(now.duration_ms)).clamp(0.0, 1.0);
                let content = ui.min_rect();
                let y = content.top() + content.height() * fraction as f32;
                ui.scroll_to_rect(
                    egui::Rect::from_min_max(
                        egui::pos2(content.left(), y),
                        egui::pos2(content.right(), y + 1.0),
                    ),
                    Some(Align::Center),
                );
            }
            // Room for the last line to rise to where a sung line sits, only
            // as far as the line being sung still has to rise.
            ui.add_space(end_room(
                ui.clip_rect().height(),
                lyrics.synced,
                sung_height,
                content_below_sung_line(sung_center, last_bottom, LINE_GAP),
            ));
        },
    );
    crate::autoscroll::lyrics(ui, scroll.id);
    repaint_while_sung(ui, &lyrics, position_ms, now.playing);
    // Scrolling by hand means the reader wants to look elsewhere; the
    // Follow button in the header picks the song back up.
    if ui.rect_contains_pointer(scroll.inner_rect)
        && ui.input(|input| input.smooth_scroll_delta.y != 0.0)
    {
        app.lyrics_following = false;
    }
    app.lyrics_line_shown = Some(active);
}

pub fn fullscreen(app: &mut App, ui: &mut egui::Ui) {
    bmth_offset_keys(app, ui.ctx());
    bmth_fullscreen_keys(app, ui.ctx());
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::Palette::dark().window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            background(app, ui, rect);
            // The empty space is the backdrop's switch, as the player bar's
            // is its visualizer's. Everything drawn after this takes its own
            // clicks, and a drag is no click.
            #[cfg(feature = "milkdrop")]
            if ui
                .interact(rect, ui.scope_id().with("lyrics-backdrop"), Sense::click())
                .clicked()
            {
                app.actions.push(Action::ToggleLyricsMilkdrop);
            }
            let top = theme::titlebar_inset(ui.ctx()) + 24.0;
            if shows_cover_card(app, rect.width()) {
                with_cover(app, ui, rect, top);
                return;
            }
            let width = fullscreen_content_width(rect.width());
            let region = Rect::from_min_max(
                pos2(rect.center().x - width / 2.0, rect.top() + top),
                pos2(rect.center().x + width / 2.0, rect.bottom()),
            );
            let mut content = ui.new_child(UiBuilder::new().max_rect(region));
            fullscreen_header(app, &mut content);
            content.add_space(20.0);
            track_heading(app, &mut content);
            content.add_space(16.0);
            fullscreen_contents(app, &mut content);
        });
}

/// The widest the lyrics get beside the cover, so lines stay easy to read.
const LYRICS_BESIDE_WIDTH: f32 = 640.0;

/// The narrowest window that shows the cover beside the lyrics; narrower
/// ones keep a single column with a small cover in the heading.
const COVER_BESIDE_MIN_WIDTH: f32 = 900.0;

/// Whether full screen shows the cover's card, which has the player controls.
pub fn shows_cover_card(app: &App, width: f32) -> bool {
    app.now_playing().is_some() && width >= COVER_BESIDE_MIN_WIDTH
}

/// Full screen with the cover large: beside the lyrics when there are
/// words to follow, and alone in the middle when there are none, a calm
/// view of what is playing.
fn with_cover(app: &mut App, ui: &mut egui::Ui, rect: Rect, top: f32) {
    let outer = Rect::from_min_max(
        pos2(rect.left() + 48.0, rect.top() + top),
        pos2(rect.right() - 48.0, rect.bottom() - 40.0),
    );
    let mut header = ui.new_child(UiBuilder::new().max_rect(outer));
    fullscreen_header(app, &mut header);
    let below = Rect::from_min_max(
        pos2(outer.left(), header.min_rect().bottom() + 24.0),
        outer.max,
    );
    // The cover moves aside only for words to read. While they load it
    // stays in the middle, so a song that turns out to have none never
    // moves at all.
    let words = matches!(&app.lyrics, Loadable::Loaded(Some(lyrics)) if !lyrics.instrumental);
    // The queue docks right while its flag is on, in both arrangements.
    // Without it the room below is untouched, preserving the stock layout.
    let gap = 64.0;
    let queue_width = if app.show_queue_panel {
        // Shared with the side panel's persisted width; the column's drag
        // strip below writes the same field.
        app.settings.queue_width.clamp(
            super::queue::FULLSCREEN_COLUMN_MIN,
            super::queue::FULLSCREEN_COLUMN_MAX,
        )
    } else {
        0.0
    };
    let queue_gap = if app.show_queue_panel { gap } else { 0.0 };
    let lyrics_end = below.right() - queue_width - queue_gap;
    if app.show_queue_panel {
        let queue_rect = Rect::from_min_max(
            pos2(below.right() - queue_width, below.top()),
            pos2(below.right(), below.bottom()),
        );
        let mut queue_ui = ui.new_child(UiBuilder::new().max_rect(queue_rect));
        super::queue::fullscreen_column(app, &mut queue_ui);
    }
    if words {
        if app.show_queue_panel {
            // The cover docks left; the lyrics take the middle that remains.
            let room = lyrics_end - below.left();
            let side = (room * 0.42).min(below.height() - CARD_EXTRA).clamp(160.0, 520.0);
            let column = Rect::from_min_size(
                pos2(below.left(), below.center().y - (side + CARD_EXTRA) / 2.0),
                vec2(side, side + CARD_EXTRA),
            );
            big_cover(app, ui, column, Align::Min);
            let lyrics_avail = lyrics_end - column.right() - gap;
            let lyrics_width = lyrics_avail.clamp(80.0, LYRICS_BESIDE_WIDTH);
            // Centre the block between the cover and the queue when there is
            // room to spare; it hugs the cover on narrow windows.
            let lyrics_x = column.right() + gap + (lyrics_avail - lyrics_width).max(0.0) / 2.0;
            let lyrics = Rect::from_min_max(
                pos2(lyrics_x, below.top()),
                pos2(lyrics_x + lyrics_width, below.bottom()),
            );
            let mut content = ui.new_child(UiBuilder::new().max_rect(lyrics));
            fullscreen_contents(app, &mut content);
        } else {
            // The cover and the lyrics are one group, centred in the window.
            let side = (below.width() * 0.38)
                .min(below.height() - CARD_EXTRA)
                .clamp(200.0, 520.0);
            let lyrics_width = (below.width() - side - gap).min(LYRICS_BESIDE_WIDTH);
            let left = below.center().x - (side + gap + lyrics_width) / 2.0;
            let column = Rect::from_min_size(
                pos2(left, below.center().y - (side + CARD_EXTRA) / 2.0),
                vec2(side, side + CARD_EXTRA),
            );
            big_cover(app, ui, column, Align::Min);
            let lyrics = Rect::from_min_max(
                pos2(column.right() + gap, below.top()),
                pos2(column.right() + gap + lyrics_width, below.bottom()),
            );
            let mut content = ui.new_child(UiBuilder::new().max_rect(lyrics));
            fullscreen_contents(app, &mut content);
        }
    } else {
        let span = Rect::from_min_max(
            pos2(below.left(), below.top()),
            pos2(lyrics_end, below.bottom()),
        );
        // Without the queue the span is the whole room, matching the stock
        // centred cover exactly.
        let min_side = if app.show_queue_panel { 160.0 } else { 200.0 };
        // Under the card: what is wrong, and a button to try again.
        let side = (span.height() - CARD_EXTRA - 110.0)
            .min(span.width() * 0.5)
            .clamp(min_side, 560.0);
        let column = Rect::from_center_size(span.center(), vec2(side, side + CARD_EXTRA));
        big_cover(app, ui, column, Align::Center);
        // Why there are no words, quietly, under the song, or that they
        // are still being fetched.
        let (heading, detail) = match &app.lyrics {
            Loadable::Loaded(Some(_)) => (
                gettext(app.locale, "Instrumental"),
                gettext(app.locale, "No timed lyrics for this track."),
            ),
            Loadable::Loaded(None) => (
                gettext(app.locale, "No lyrics"),
                gettext(app.locale, "No lyrics found for this track."),
            ),
            Loadable::Failed(error) => (
                gettext(
                    app.locale,
                    // Translators: Keep {error} unchanged. It is the original failure detail.
                    "Couldn't fetch the lyrics: {error}",
                )
                .replace("{error}", error)
                .into(),
                Default::default(),
            ),
            Loadable::NotLoaded | Loadable::Loading => {
                (gettext(app.locale, "Loading…"), Default::default())
            }
        };
        let heading = ui.painter().text(
            pos2(column.center().x, column.bottom() + 24.0),
            egui::Align2::CENTER_TOP,
            heading,
            theme::semibold(13.0),
            Color32::from_gray(200),
        );
        if matches!(app.lyrics, Loadable::Failed(_)) {
            let retry = Rect::from_center_size(
                pos2(column.center().x, heading.bottom() + 24.0),
                vec2(column.width(), 32.0),
            );
            let mut retry_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(retry)
                    .layout(Layout::top_down(Align::Center)),
            );
            let label = gettext(app.locale, "Try again");
            if theme::pill_button(&mut retry_ui, &theme::Palette::dark(), &label, false).clicked() {
                app.actions.push(Action::RetryLyrics);
            }
            return;
        }
        ui.painter().text(
            pos2(column.center().x, heading.bottom() + 4.0),
            egui::Align2::CENTER_TOP,
            detail,
            theme::regular(13.0),
            Color32::from_gray(170),
        );
    }
}

/// The playing song's cover filling the top of `column`, with its title and
/// artists beneath, aligned to its left edge or centred.
fn big_cover(app: &mut App, ui: &mut egui::Ui, column: Rect, align: Align) {
    let Some(now) = app.now_playing() else {
        return;
    };
    let side = column.width();
    let cover = Rect::from_min_size(column.min, vec2(side, side));
    let radius = 10.0;
    // BMTH fork: the cover, its controls and its words share one glassy card.
    let card = Rect::from_min_max(column.min, pos2(column.right(), column.bottom())).expand(14.0);
    // Its own clicks, so a near miss of a control never switches the backdrop.
    ui.interact(card, ui.scope_id().with("cover-card"), Sense::click());
    ui.painter().rect(
        card,
        16.0,
        Color32::from_black_alpha(90),
        egui::Stroke::new(1.0, Color32::from_white_alpha(28)),
        egui::StrokeKind::Inside,
    );
    ui.painter().add(
        egui::epaint::Shadow {
            offset: [0, 18],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(140),
        }
        .as_shape(cover, radius),
    );
    widgets::playing_cover(
        ui,
        &theme::Palette::dark(),
        app.backend.art(),
        "fullscreen-lyrics",
        now.art_url.as_deref().or(now.art_small.as_deref()),
        cover,
        radius,
    );
    let art = now.art_url.is_some() || now.art_small.is_some();
    cover_opens_immersive(app, ui, cover, art);
    let below = card_controls(app, ui, &now, column, cover);
    let words = Rect::from_min_max(pos2(column.left(), below + 12.0), column.max);
    let mut text = ui.new_child(
        UiBuilder::new()
            .max_rect(words)
            .layout(Layout::top_down(align)),
    );
    text.spacing_mut().item_spacing.y = 4.0;
    text.add(
        egui::Label::new(
            egui::RichText::new(&now.title)
                .font(theme::semibold(22.0))
                .color(Color32::WHITE),
        )
        .truncate(),
    );
    text.add(
        egui::Label::new(
            egui::RichText::new(&now.subtitle)
                .font(theme::regular(14.0))
                .color(Color32::from_gray(225)),
        )
        .truncate(),
    );
    // BMTH fork: the listener's own note about the song.
    let notes = app.dirs.config.join(crate::curiosities::FILE);
    if let Some(note) = app.bmth_curiosities.note(ui.ctx(), &notes, &now.uri, &now.title) {
        text.add_space(10.0);
        text.add(
            egui::Label::new(
                egui::RichText::new(note)
                    .font(theme::regular(13.0))
                    .italics()
                    .color(Color32::from_gray(200)),
            )
            .wrap(),
        );
    }
}

/// BMTH fork: how much taller than wide the cover's card is, for the
/// controls, the time and the song's name under the cover.
const CARD_EXTRA: f32 = 150.0;

/// BMTH fork: the player's buttons and the song's time under the cover, as
/// one row each. Returns where they end.
fn card_controls(app: &mut App, ui: &mut egui::Ui, now: &crate::app::NowPlaying, column: Rect, cover: Rect) -> f32 {
    let accent = lyric_accent(app, ui.ctx());
    let dim = Color32::from_gray(210);
    let row = Rect::from_min_size(pos2(column.left(), cover.bottom() + 10.0), vec2(column.width(), 36.0));
    let cell = row.width() / 5.0;
    let (repeat_icon, repeat_on) = match now.repeat {
        crate::player::RepeatMode::Off => (Icon::Repeat, false),
        crate::player::RepeatMode::Context => (Icon::Repeat, true),
        crate::player::RepeatMode::Track => (Icon::Repeat1, true),
    };
    let buttons = [
        (Icon::Shuffle, now.shuffle, "Shuffle", Action::ToggleShuffle),
        (Icon::SkipBackFilled, false, "Previous", Action::Previous),
        (if now.playing { Icon::PauseFilled } else { Icon::PlayFilled }, false, if now.playing { "Pause" } else { "Play" }, Action::TogglePlay),
        (Icon::SkipForwardFilled, false, "Next", Action::Next),
        (repeat_icon, repeat_on, "Repeat", Action::CycleRepeat),
    ];
    for (index, (icon, on, tip, action)) in buttons.into_iter().enumerate() {
        let slot = Rect::from_min_size(pos2(row.left() + cell * index as f32, row.top()), vec2(cell, row.height()));
        let mut slot_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(slot)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        let size = if index == 2 { 22.0 } else { 18.0 };
        if theme::icon_button(&mut slot_ui, icon, size, if on { accent } else { dim }, Color32::WHITE, &gettext(app.locale, tip))
            .clicked()
        {
            app.actions.push(action);
        }
    }
    // The time: elapsed, a bar to click or drag along, and the length.
    let time = Rect::from_min_size(pos2(column.left(), row.bottom() + 8.0), vec2(column.width(), 16.0));
    let clock = |ms: u32| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
    let font = theme::regular(11.0);
    let bar = Rect::from_min_max(pos2(time.left() + 40.0, time.center().y - 2.0), pos2(time.right() - 40.0, time.center().y + 2.0));
    let seek = ui
        .interact(bar.expand2(vec2(0.0, 6.0)), ui.scope_id().with("card-seek"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let pointed = seek
        .interact_pointer_pos()
        .map(|pointer| (((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * now.duration_ms as f32) as u32);
    // While dragged, the bar and the time show where a release would land.
    let position_ms = pointed.filter(|_| seek.dragged()).unwrap_or(now.position_ms);
    let painter = ui.painter();
    painter.text(time.left_center(), egui::Align2::LEFT_CENTER, clock(position_ms), font.clone(), dim);
    painter.text(time.right_center(), egui::Align2::RIGHT_CENTER, clock(now.duration_ms), font, dim);
    let done = if now.duration_ms > 0 { (position_ms as f32 / now.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    painter.rect_filled(bar, 2.0, Color32::from_white_alpha(50));
    painter.rect_filled(Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * done, bar.bottom())), 2.0, Color32::WHITE);
    if (seek.clicked() || seek.drag_stopped())
        && now.duration_ms > 0
        && let Some(at_ms) = pointed
    {
        app.actions.push(Action::Seek(at_ms));
    }
    time.bottom()
}

fn fullscreen_content_width(viewport_width: f32) -> f32 {
    let available = (viewport_width - 48.0).max(0.0);
    (viewport_width * 0.72).clamp(400.0, 960.0).min(available)
}

fn preferred_backdrop_art(small: Option<String>, large: Option<String>) -> Option<String> {
    small.or(large)
}

/// How bright the brightest of the picture may stay behind the words, so a
/// white preset reads like the dimmed art does.
const BACKDROP_GLOW: f32 = 0.2;
/// The dimming's limits: even a dark preset's sparks stay this far under the
/// white of the words, and a bright one is never lost altogether.
const BACKDROP_DIM: std::ops::RangeInclusive<f32> = 0.2..=0.32;

/// How much of the picture's brightness to keep, for one this bright.
fn backdrop_dim(glow: f32) -> f32 {
    (BACKDROP_GLOW / glow.max(0.01)).clamp(*BACKDROP_DIM.start(), *BACKDROP_DIM.end())
}

/// MilkDrop filling `rect`, dimmed so the words stay clear whatever it draws.
/// `false` leaves the art: there is no picture yet, or none to be had.
#[cfg(feature = "milkdrop")]
fn milkdrop_backdrop(app: &mut App, ui: &mut egui::Ui, rect: Rect) -> bool {
    use crate::milkdrop::pane::{Picture, UV};
    if !app.milkdrop_behind_lyrics() {
        return false;
    }
    let ctx = ui.ctx().clone();
    let pixels = rect.size() * ctx.pixels_per_point();
    let picture = app.milkdrop_picture(&ctx, [pixels.x, pixels.y]);
    let Picture::Frame(texture) = picture else {
        if picture == Picture::Waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            // No MilkDrop to be had: as if the art was never clicked.
            app.actions.push(Action::LeaveImmersive);
        }
        return false;
    };
    app.immersive_arrived();
    let dim = ctx.animate_value_with_time(
        egui::Id::unique("lyrics-backdrop-dim"),
        backdrop_dim(app.milkdrop_glow()),
        crate::motion::seconds(&ctx, 0.5),
    );
    let tint = Color32::from_gray((dim * 255.0).round() as u8);
    // BMTH fork: the picture leans towards the cover's colour.
    let tint = match app.now_playing_tint() {
        Some(cover) => {
            let cover = blend(Color32::WHITE, cover, 0.55);
            Color32::from(egui::Rgba::from(cover) * egui::Rgba::from(tint))
        }
        None => tint,
    };
    ui.painter()
        .with_clip_rect(rect)
        .image(texture, rect, UV, tint);
    if app.now_playing().is_some_and(|now| now.playing) {
        theme::visualiser_frame(&ctx, Some(app.milkdrop_pane_fps()));
    }
    true
}

/// MilkDrop alone, edge to edge and at full brightness, under the root of the
/// window so that the player bar comes and goes over it without resizing it.
/// Returns whether the controls show.
#[cfg(feature = "milkdrop")]
pub fn immersive(app: &mut App, ui: &mut egui::Ui) -> bool {
    use crate::milkdrop::pane::{Picture, UV};
    let ctx = ui.ctx().clone();
    let rect = ctx.viewport_rect();
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    let pixels = rect.size() * ctx.pixels_per_point();
    match app.milkdrop_picture(&ctx, [pixels.x, pixels.y]) {
        Picture::Frame(texture) => {
            ui.painter().image(texture, rect, UV, Color32::WHITE);
        }
        Picture::Waiting => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
        Picture::None => app.actions.push(Action::LeaveImmersive),
    }
    if app.now_playing().is_some_and(|now| now.playing) {
        theme::visualiser_frame(&ctx, Some(app.milkdrop_pane_fps()));
    }
    let moved = ctx.input(|input| input.pointer.delta() != egui::Vec2::ZERO);
    let now = ctx.input(|input| input.time);
    let left = app.immersive_controls(moved, now);
    match left {
        Some(left) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(left)),
        None => ctx.set_cursor_icon(egui::CursorIcon::None),
    }
    left.is_some()
}

/// Everything in immersive mode that is not a control: any click there brings
/// the view back.
#[cfg(feature = "milkdrop")]
pub fn immersive_click(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(Frame::new())
        .show(ui, |ui| {
            let rect = ui.max_rect();
            if ui
                .interact(rect, ui.scope_id().with("immersive"), Sense::click())
                .clicked()
            {
                app.actions.push(Action::LeaveImmersive);
            }
        });
}

/// The cover is the way into immersive mode, if there is MilkDrop to go to.
fn cover_opens_immersive(app: &mut App, ui: &egui::Ui, cover: Rect, art: bool) {
    #[cfg(feature = "milkdrop")]
    if art
        && ui
            .interact(cover, ui.scope_id().with("lyrics-cover"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        app.actions.push(Action::EnterImmersive);
    }
    #[cfg(not(feature = "milkdrop"))]
    let _ = (app, ui, cover, art);
}

fn background(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    theme::apply_local(ui, &theme::Palette::dark());
    #[cfg(feature = "milkdrop")]
    if milkdrop_backdrop(app, ui, rect) {
        return;
    }
    let art = app
        .now_playing()
        .and_then(|now| preferred_backdrop_art(now.art_small, now.art_url));
    let painter = ui.painter().with_clip_rect(rect);
    let image = app
        .lyrics_backdrop
        .texture(ui.ctx(), app.backend.art(), art.as_deref())
        .map(|texture| (texture.id(), texture.resolution_vec2()));
    // Art that fills its picture is one layer the size of the window, already
    // as dark as it ends up. The art, a veil and a gradient were three, and
    // every frame draws them all again, whatever small thing moved.
    let (tint, veil) = backdrop_layers(image.map(|_| app.lyrics_backdrop.is_opaque()));
    if let (Some((texture, size)), Some(tint)) = (image, tint) {
        let uv = cover_uv(rect.size(), size);
        let tint = tint.map(Color32::from_gray);
        painter.add(shaded_image(texture, rect, uv, tint));
    }
    if let Some(veil) = veil {
        let [top, bottom] = veil.map(Color32::from_black_alpha);
        painter.add(widgets::vertical_gradient(rect, top, bottom));
    }
    liquid_blobs(app, ui.ctx(), &painter, rect);
}

/// BMTH fork: wide soft patches of the cover's colours drifting over the
/// backdrop. They move with the song's position, so they rest when it
/// pauses and need no frames of their own.
fn liquid_blobs(app: &App, ctx: &egui::Context, painter: &egui::Painter, rect: Rect) {
    let Some(colors) = app.now_playing_palette() else {
        return;
    };
    let t = app.now_playing().map_or(0.0, |now| now.position_ms as f32 / 1000.0) * 0.06;
    let reach = rect.width().max(rect.height()) * 0.42;
    for (index, [r, g, b]) in colors.iter().take(4).enumerate() {
        let phase = index as f32 * 1.9;
        let center = pos2(
            rect.left() + rect.width() * (0.5 + 0.38 * (t + phase).sin()),
            rect.top() + rect.height() * (0.5 + 0.34 * (t * 0.8 + phase * 1.3).cos()),
        );
        let radius = reach * (0.75 + 0.12 * index as f32);
        painter.add(radial_glow(center, radius, eased(ctx, ("blob", index), Color32::from_rgba_unmultiplied(*r, *g, *b, 64))));
    }
}

/// A disc of `color` at its centre fading to nothing at `radius`.
fn radial_glow(center: egui::Pos2, radius: f32, color: Color32) -> egui::Shape {
    const RIM: u32 = 48;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for step in 0..RIM {
        let angle = std::f32::consts::TAU * step as f32 / RIM as f32;
        mesh.colored_vertex(center + radius * vec2(angle.cos(), angle.sin()), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1 + step, 1 + (step + 1) % RIM);
    }
    egui::Shape::mesh(mesh)
}

/// How much of its light the backdrop keeps at the top of the view and at
/// the bottom. It darkens downwards, so the words and the player bar read
/// over any cover.
const BACKDROP_LIGHT: [f32; 2] = [135.0 / 255.0, 135.0 / 255.0 * 160.0 / 255.0];

/// The tint of the blurred art before anything darkens it.
const BACKDROP_ART: u8 = 180;

/// What the backdrop paints, each as its shade at the top and at the bottom
/// of the view: the tint of the blurred art, and black over the whole view.
///
/// `art` is whether the art fills its whole picture, `None` while there is
/// no art. Art that does is tinted as dark as the black would make it and
/// needs no black: one layer the size of the window instead of two. A cover
/// with see-through parts shows the window through them, which only the
/// black darkens, so it keeps its own tint and the black over it. Without
/// art the black lies over the bare window.
fn backdrop_layers(art: Option<bool>) -> (Option<[u8; 2]>, Option<[u8; 2]>) {
    let black = BACKDROP_LIGHT.map(|light| (255.0 * (1.0 - light)).round() as u8);
    match art {
        Some(true) => {
            let tint = |light: f32| (f32::from(BACKDROP_ART) * light).round() as u8;
            (Some(BACKDROP_LIGHT.map(tint)), None)
        }
        Some(false) => (Some([BACKDROP_ART; 2]), Some(black)),
        None => (None, Some(black)),
    }
}

/// `texture` over `rect`, cut to `uv` and tinted from `top` down to `bottom`.
fn shaded_image(
    texture: egui::TextureId,
    rect: Rect,
    uv: Rect,
    [top, bottom]: [Color32; 2],
) -> egui::Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    for (pos, uv, color) in [
        (rect.left_top(), uv.left_top(), top),
        (rect.right_top(), uv.right_top(), top),
        (rect.right_bottom(), uv.right_bottom(), bottom),
        (rect.left_bottom(), uv.left_bottom(), bottom),
    ] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    egui::Shape::mesh(mesh)
}

fn cover_uv(view: egui::Vec2, image: egui::Vec2) -> Rect {
    let ratio = (view.x / view.y.max(1.0)) / (image.x / image.y.max(1.0));
    let size = if ratio > 1.0 {
        vec2(1.0, 1.0 / ratio)
    } else {
        vec2(ratio, 1.0)
    };
    Rect::from_center_size(pos2(0.5, 0.5), size)
}

fn fullscreen_header(app: &mut App, ui: &mut egui::Ui) {
    let palette = theme::Palette::dark();
    ui.horizontal(|ui| {
        theme::text(
            ui,
            gettext(app.locale, "Lyrics"),
            theme::bold(18.0),
            palette.text,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::Shrink,
                18.0,
                palette.text,
                palette.text,
                &gettext(app.locale, "Leave full screen (Esc)"),
            )
            .clicked()
            {
                app.actions.push(Action::SetLyricsFullscreen(false));
            }
            let loaded = matches!(&app.lyrics, Loadable::Loaded(Some(_)));
            // BMTH fork: show mode (G) and timing by hand (E).
            if loaded {
                if theme::pill_button(ui, &palette, "Sincronizar (E)", app.bmth_sync_edit.is_some()).clicked() && app.bmth_sync_edit.is_none() {
                    start_sync_edit(app);
                }
                let synced = matches!(&app.lyrics, Loadable::Loaded(Some(lyrics)) if lyrics.synced);
                if synced && theme::pill_button(ui, &palette, "Modo show (G)", app.bmth_show_mode).clicked() {
                    app.bmth_show_mode = !app.bmth_show_mode;
                }
            }
            if loaded
                && !app.lyrics_following
                && theme::pill_button(
                    ui,
                    &palette,
                    &pgettext(app.locale, "lyrics", "Follow"),
                    false,
                )
                .clicked()
            {
                app.actions.push(Action::FollowLyrics);
            }
        });
    });
}

fn track_heading(app: &mut App, ui: &mut egui::Ui) {
    if let Some(now) = app.now_playing() {
        ui.horizontal(|ui| {
            let size = 52.0;
            let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
            widgets::playing_cover(
                ui,
                &theme::Palette::dark(),
                app.backend.art(),
                "lyrics-heading",
                app.small_art(&now, size),
                rect,
                4.0,
            );
            let art = now.art_url.is_some() || now.art_small.is_some();
            cover_opens_immersive(app, ui, rect, art);
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&now.title)
                            .font(theme::semibold(22.0))
                            .color(Color32::WHITE),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&now.subtitle)
                            .font(theme::regular(13.0))
                            .color(Color32::from_gray(235)),
                    )
                    .truncate(),
                );
            });
        });
    }
}

fn fullscreen_contents(app: &mut App, ui: &mut egui::Ui) {
    let accent = lyric_accent(app, ui.ctx());
    let palette = theme::Palette::dark();
    let Some(now) = app.now_playing() else {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Mic,
            &gettext(app.locale, "Nothing playing"),
            &gettext(app.locale, "Play a song to see its lyrics."),
        );
        return;
    };
    let lyrics = match &app.lyrics {
        Loadable::NotLoaded | Loadable::Loading => {
            widgets::loading_row(ui, &palette, app.locale);
            return;
        }
        Loadable::Failed(error) => {
            let message = gettext(
                app.locale,
                // Translators: Keep {error} unchanged. It is the original failure detail.
                "Couldn't fetch the lyrics: {error}",
            )
            .replace("{error}", error);
            ui.add_space(8.0);
            theme::text(ui, message, theme::regular(13.0), palette.text);
            ui.add_space(8.0);
            if theme::pill_button(ui, &palette, &gettext(app.locale, "Try again"), false).clicked()
            {
                app.actions.push(Action::RetryLyrics);
            }
            return;
        }
        Loadable::Loaded(None) => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Mic,
                &gettext(app.locale, "No lyrics"),
                &gettext(app.locale, "No lyrics found for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) if lyrics.instrumental => {
            widgets::empty_state(
                ui,
                &palette,
                Icon::Music,
                &gettext(app.locale, "Instrumental"),
                &gettext(app.locale, "No timed lyrics for this track."),
            );
            return;
        }
        Loadable::Loaded(Some(lyrics)) => lyrics.clone(),
    };

    let offset = bmth_offset(app);
    let position_ms = bmth_position(app, now.position_ms);
    let active = lyrics.active_line(position_ms);
    // BMTH fork: timing by hand, and show mode, take the whole column.
    let artist = now.artists.first().map_or("", |artist| artist.name.as_str()).to_owned();
    let font = |size: f32| if theme::is_loved(&artist) { theme::lyric_for(size, &artist) } else { theme::bold(size) };
    if let Some(edit) = &app.bmth_sync_edit {
        sync_edit_view(ui, edit, &font, accent);
        return;
    }
    if app.bmth_show_mode && lyrics.synced {
        show_mode(ui, &lyrics, active, position_ms, &font, accent);
        repaint_while_sung(ui, &lyrics, position_ms, now.playing);
        return;
    }
    // A Follow click resets the remembered line after drawing. Other frames
    // record the shown line before any line-click action restores following.
    if !app
        .actions
        .iter()
        .any(|action| matches!(action, Action::FollowLyrics))
    {
        app.actions.push(Action::LyricsLineShown(active));
    }
    let viewport = ui.available_rect_before_wrap();
    let manual_scroll = ui.rect_contains_pointer(viewport)
        && ui.input(|input| {
            input.smooth_scroll_delta.y != 0.0
                || (input.pointer.primary_down() && input.pointer.delta().y != 0.0)
        });
    let following = app.lyrics_following && !manual_scroll;
    let follow = following && app.lyrics_line_shown != Some(active);
    let animation = crate::motion::scroll(ui.ctx(), 0.45);
    let size = (ui.available_width() * 0.046).clamp(28.0, 42.0);
    // The line being sung takes the theme's accent, though the view is
    // always dark, and grows; each line wraps
    // for its full size all along, so growing can't rewrap its words.
    // A line takes 300 ms to light up or fade.
    // A moving picture asks more of the quiet lines than a still one.
    let quiet = palette
        .text
        .gamma_multiply(if app.milkdrop_behind_lyrics() {
            0.62
        } else {
            0.42
        });
    ui.spacing_mut().scroll.fade.strength = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(("fullscreen-lyrics-scroll", &now.uri))
        .auto_shrink([false, false])
        .show(ui, |ui| {
          // BMTH fork: every line centred under the last.
          ui.with_layout(Layout::top_down(Align::Center), |ui| {
            // Before the first line there is nothing to highlight, so the
            // panel sits at the top rather than wherever it was left.
            if follow && lyrics.synced && active.is_none() {
                let top = ui.cursor().min;
                ui.scroll_to_rect_animation(
                    egui::Rect::from_min_size(top, egui::vec2(1.0, 1.0)),
                    Some(Align::Min),
                    animation,
                );
            }
            // Room for the first line to sit where a sung line sits.
            let padding = if lyrics.synced {
                (viewport.height() * SUNG_LINE_AT - size).max(12.0)
            } else {
                12.0
            };
            ui.add_space(padding);
            // Where the line being sung and the last line end, for the room
            // the last line needs below it.
            let mut sung_center = None;
            let mut sung_height = 0.0;
            let mut last_bottom = 0.0;
            for (index, line) in lyrics.lines.iter().enumerate() {
                let is_active = active == Some(index);
                let lit = ui.ctx().animate_bool_with_time(
                    egui::Id::unique("lyric-line").with(("fullscreen", &now.uri, index)),
                    is_active,
                    crate::motion::seconds(ui.ctx(), 0.3),
                );
                // BMTH fork: lines fade further the farther they are from
                // the sung one.
                let distance = active.map_or(3, |a| a.abs_diff(index)) as f32;
                let quiet = quiet.gamma_multiply((1.0 - 0.22 * distance).max(0.4));
                let color = if lyrics.synced {
                    blend(quiet, accent.gamma_multiply(0.35), lit)
                } else {
                    palette.text
                };
                let progress = if is_active && lyrics.synced {
                    line_progress(&lyrics, index, position_ms)
                } else {
                    None
                };
                let grown = if lyrics.synced {
                    1.0 + (SUNG_LINE_GROWTH - 1.0) * lit
                } else {
                    1.0
                };
                // On its way between quiet and sung, a line is the nearer
                // size's letters scaled, never a size of its own.
                let (drawn, scale) = drawn_from(grown);
                let wrap = ui.available_width() / SUNG_LINE_GROWTH * drawn;
                // BMTH fork: each loved band's own face.
                // anyone else sings in heavy letters.
                let font = if theme::is_loved(&artist) {
                    theme::lyric_for(size * drawn, &artist)
                } else {
                    theme::bold(size * drawn)
                };
                // A timed line with no words is the band playing on.
                let text = if line.text.is_empty() && lyrics.synced {
                    "\u{266a}"
                } else {
                    line.text.as_str()
                };
                // Untimed words have nowhere to jump to, but a click on them
                // is still on a line, so it must not reach the backdrop.
                let sense = Sense::click();
                let galley =
                    crate::bidi::layout(ui.painter(), text, font, color, wrap, usize::MAX, None);
                let galley = scaled(galley, scale);
                let center = ui.cursor().top() + galley.size().y * 0.5;
                let edge = ((center - viewport.top()).min(viewport.bottom() - center)
                    / (size * 2.0))
                    .clamp(0.0, 1.0);
                let response = ui
                    .with_layout(Layout::top_down(if line.opposite { Align::Max } else { Align::Center }), |ui| {
                        ui.multiply_opacity(edge * edge * (3.0 - 2.0 * edge));
                        let response = ui.add(egui::Label::new(galley.clone()).sense(sense));
                        if let Some(progress) = progress {
                            karaoke_fill(ui, &galley, response.rect.min, progress, accent);
                        }
                        response
                    })
                    .inner;
                let rect = response.rect;
                if is_active {
                    sung_center = Some(rect.center().y);
                    sung_height = rect.height();
                }
                if lyrics.synced
                    && response.clicked()
                    && let Some(at_ms) = line.at_ms
                {
                    app.actions.push(Action::Seek(at_ms.saturating_add_signed(offset.saturating_neg())));
                    app.actions.push(Action::FollowLyrics);
                }
                if is_active && follow {
                    show_sung_line(ui, rect, Some(animation));
                }
                reading(ui, line, size * 0.5, color);
                last_bottom = ui.min_rect().bottom();
                // BMTH fork: the dots sit under the middle of the centred line.
                interlude_space(ui, &lyrics, index, is_active, position_ms, rect.center().x - 16.0, accent, FULLSCREEN_LINE_GAP);
            }
            // Words without timing can only be followed by the clock: sit
            // at the part of the text the song is probably at.
            if following && !lyrics.synced && now.duration_ms > 0 {
                let fraction =
                    (f64::from(now.position_ms) / f64::from(now.duration_ms)).clamp(0.0, 1.0);
                let content = ui.min_rect();
                let y = content.top() + content.height() * fraction as f32;
                ui.scroll_to_rect_animation(
                    egui::Rect::from_min_max(
                        egui::pos2(content.left(), y),
                        egui::pos2(content.right(), y + 1.0),
                    ),
                    Some(Align::Center),
                    animation,
                );
            }
            // Room for the last line to rise to where a sung line sits, only
            // as far as the line being sung still has to rise.
            ui.add_space(end_room(
                viewport.height(),
                lyrics.synced,
                sung_height,
                content_below_sung_line(sung_center, last_bottom, FULLSCREEN_LINE_GAP),
            ));
          });
        });
    // Scrolling by hand means the reader wants to look elsewhere; the
    // Follow button in the header picks the song back up.
    if manual_scroll && app.lyrics_following {
        app.actions.push(Action::PauseLyricsFollow);
    }
    repaint_while_sung(ui, &lyrics, position_ms, now.playing);
}

/// Wakes the view for its next change while the song plays.
fn repaint_while_sung(ui: &egui::Ui, lyrics: &crate::lyrics::Lyrics, position_ms: u32, playing: bool) {
    if playing && let Some(wait) = next_frame_ms(lyrics, position_ms) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(u64::from(wait)));
    }
}

/// How long until timed lyrics next look different: a frame while a line
/// fills or the interlude dots run, else until the next line.
fn next_frame_ms(lyrics: &crate::lyrics::Lyrics, position_ms: u32) -> Option<u32> {
    if !lyrics.synced {
        return None;
    }
    let moving = lyrics.active_line(position_ms).is_some_and(|index| {
        line_progress(lyrics, index, position_ms).is_some_and(|progress| progress < 1.0) || interlude(lyrics, index, position_ms).is_some()
    });
    if moving {
        return Some(33);
    }
    lyrics.lines.iter().filter_map(|line| line.at_ms).find(|at| *at > position_ms).map(|next| next - position_ms)
}

#[cfg(test)]
mod tests {
    use super::{fullscreen_content_width, preferred_backdrop_art};

    /// The room past the last line is only what the centre of the line being
    /// sung still needs to reach its place: none when the lines below already
    /// fill the view, and more as they run out.
    #[test]
    fn room_after_the_sung_line_is_only_what_it_still_needs() {
        let h = 1000.0;
        assert_eq!(super::room_after_sung_line(h, 100.0, None), 0.0);
        assert_eq!(super::room_after_sung_line(h, 100.0, Some(5000.0)), 0.0);
        // From a centre 400 to a last bottom 900, plus the 27 gap, the
        // room left under a 100-tall row is 273.
        let below = super::content_below_sung_line(Some(400.0), 900.0, 27.0);
        assert_eq!(below, Some(527.0));
        assert_eq!(super::room_after_sung_line(h, 100.0, below), 273.0);
    }

    /// A row too tall for the follow position to let it rise is clamped to
    /// the top, so its room is measured from there rather than 20% down.
    #[test]
    fn a_tall_sung_row_does_not_need_room_above_its_clamped_follow() {
        let h = 1000.0;
        // A 600-tall final row: above clamps to zero, so only the 300 below
        // its centre and the 27 gap need room.
        let below = super::content_below_sung_line(Some(300.0), 600.0, 27.0);
        assert_eq!(super::above_sung_line(h, 600.0), 0.0);
        assert_eq!(below, Some(327.0));
        assert_eq!(super::room_after_sung_line(h, 600.0, below), 373.0);
        // A short row still rises to SUNG_LINE_AT.
        assert_eq!(super::above_sung_line(h, 100.0), 150.0);
    }

    /// Words without timing have no sung line to raise, so both views keep a
    /// small floor at the end instead of 80% of the view.
    #[test]
    fn untimed_lyrics_leave_only_the_small_end_floor() {
        let h = 1000.0;
        assert_eq!(super::end_room(h, false, 0.0, None), 60.0);
        assert_eq!(super::end_room(h, false, 0.0, Some(900.0)), 60.0);
        assert_ne!(
            super::end_room(h, false, 0.0, None),
            h * (1.0 - super::SUNG_LINE_AT)
        );
        // The timed path still returns what the sung line needs.
        assert_eq!(super::end_room(h, true, 100.0, Some(527.0)), 273.0);
    }

    /// A line growing into the sung line is laid out at one of two sizes all
    /// the way, and scaled to the rest, so the font atlas is asked for two
    /// sizes however long the songs go on.
    #[test]
    fn a_growing_line_is_drawn_from_the_quiet_or_the_sung_letters() {
        growing_line();
    }

    /// A slowly sung line is still being sung past the usual pace, and the
    /// view asks for frames only while something moves.
    #[test]
    fn a_slow_line_fills_to_its_last_word_before_the_dots() {
        let line = |at, text: &str, word_ms: Vec<u32>| crate::lyrics::Line { at_ms: Some(at), text: text.into(), word_ms, ..Default::default() };
        let lyrics = crate::lyrics::Lyrics {
            lines: vec![line(1_000, "so slow", vec![1_000, 5_000]), line(12_000, "next", Vec::new())],
            synced: true,
            ..Default::default()
        };
        assert!(super::interlude(&lyrics, 0, 4_000).is_none());
        assert!(super::line_progress(&lyrics, 0, 5_300).unwrap() < 1.0);
        assert!(super::interlude(&lyrics, 0, 6_000).is_some());
        assert_eq!(super::next_frame_ms(&lyrics, 0), Some(1_000));
        assert_eq!(super::next_frame_ms(&lyrics, 4_000), Some(33));
        assert_eq!(super::next_frame_ms(&lyrics, 60_000), None);
    }

    #[test]
    fn song_offsets_stay_within_five_seconds_and_leave_the_map_at_zero() {
        let mut offsets = std::collections::BTreeMap::new();
        let uri = || "spotify:track:a".to_string();
        assert_eq!(super::bump_song_offset(&mut offsets, uri(), -100), -100);
        assert_eq!(offsets.get("spotify:track:a"), Some(&-100));
        assert_eq!(super::bump_song_offset(&mut offsets, uri(), 100), 0);
        assert!(offsets.is_empty(), "back at 0 leaves the map");
        for _ in 0..80 {
            super::bump_song_offset(&mut offsets, uri(), 100);
        }
        assert_eq!(offsets.get("spotify:track:a"), Some(&5_000));
        assert_eq!(super::bump_song_offset(&mut offsets, uri(), 0), 0);
        assert!(offsets.is_empty());
    }

    fn growing_line() {
        let sung = super::SUNG_LINE_GROWTH;
        for step in 0..=300 {
            let grown = 1.0 + (sung - 1.0) * step as f32 / 300.0;
            let (drawn, scale) = super::drawn_from(grown);
            assert!(drawn == 1.0 || drawn == sung, "step {step}");
            assert!((drawn * scale - grown).abs() < 1e-6, "step {step}");
        }
        // At rest a line is its letters as they were drawn.
        assert_eq!(super::drawn_from(1.0), (1.0, 1.0));
        assert_eq!(super::drawn_from(sung), (sung, 1.0));
    }

    /// A lyric line laid out at `size` points.
    fn line(ui: &egui::Ui, size: f32) -> std::sync::Arc<egui::Galley> {
        line_of(ui, "Words of a song", size)
    }

    /// `text` as a lyric line laid out at `size` points.
    fn line_of(ui: &egui::Ui, text: &str, size: f32) -> std::sync::Arc<egui::Galley> {
        crate::bidi::layout(
            ui.painter(),
            text,
            crate::theme::bold(size),
            egui::Color32::WHITE,
            f32::INFINITY,
            usize::MAX,
            None,
        )
    }

    /// What the font atlas holds after a pass that draws `pass`.
    fn atlas_after(ctx: &egui::Context, pass: impl Fn(&egui::Ui)) -> egui::ColorImage {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| pass(ui));
        output.textures_delta.clear();
        ctx.fonts(|fonts| fonts.image())
    }

    /// A scaled line takes the room of its size and is made of the letters
    /// already in the font atlas, where a line laid out at a size of its own
    /// adds its letters to it.
    #[test]
    fn a_scaled_line_adds_no_letters_to_the_font_atlas() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        // Fonts set on a context take effect from its next pass.
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let before = atlas_after(&ctx, |ui| {
            let _galley = line(ui, 30.0);
        });
        let after = atlas_after(&ctx, |ui| {
            let size = line(ui, 30.0).size();
            for step in 1..=20 {
                let scale = 1.0 + 0.15 * step as f32 / 20.0;
                let grown = super::scaled(line(ui, 30.0), scale).size();
                assert!((grown.x - size.x * scale).abs() < 0.01, "step {step}");
                assert!((grown.y - size.y * scale).abs() < 0.01, "step {step}");
            }
        });
        assert!(before == after, "a scaled line added letters");
        let resized = atlas_after(&ctx, |ui| {
            let _galley = line(ui, 31.5);
        });
        assert!(after != resized, "a size of its own adds its letters");
    }

    /// Whether every letter `galley` draws has its middle inside the span
    /// its glyph says it takes.
    fn letters_in_place(galley: &egui::Galley) -> bool {
        galley.rows.iter().all(|placed| {
            let row = &placed.row;
            row.glyphs.iter().all(|glyph| {
                if glyph.uv_rect.is_nothing() {
                    return true;
                }
                let first = glyph.first_vertex as usize;
                let quad = &row.visuals.mesh.vertices[first..first + 4];
                let middle = quad.iter().map(|vertex| vertex.pos.x).sum::<f32>() / 4.0;
                (glyph.pos.x..=glyph.max_x()).contains(&middle)
            })
        })
    }

    /// A scaled line's glyphs say where its letters now are. An emoji's
    /// picture is painted from its glyph, so on a growing line it would
    /// otherwise stay where the emoji was laid out, off its place by more
    /// the further along the line it is.
    #[test]
    fn a_scaled_line_keeps_each_glyph_under_its_letter() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        // Fonts set on a context take effect from its next pass.
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let text = "Words of a song that goes on \u{1F600} and on";
            let laid_out = line_of(ui, text, 30.0);
            assert!(letters_in_place(&laid_out), "as laid out");
            for scale in [0.935, 1.05, 1.075] {
                let scaled = super::scaled(laid_out.clone(), scale);
                assert!(letters_in_place(&scaled), "scaled by {scale}");
            }
        });
        output.textures_delta.clear();
    }

    /// The backdrop is one layer as dark as the three it was: the art at 180
    /// of 255, under black at 120, under a gradient to black that reached 95
    /// at the bottom. Without art the same black lies over the bare window.
    #[test]
    fn the_backdrop_is_one_layer_as_dark_as_the_three_it_was() {
        let veiled = 1.0 - 120.0 / 255.0;
        let shaded = veiled * (1.0 - 95.0 / 255.0);
        let (tint, veil) = super::backdrop_layers(Some(true));
        let art = |light: f32| (180.0 * light).round() as u8;
        assert_eq!(tint, Some([art(veiled), art(shaded)]));
        assert_eq!(tint, Some([95, 60]));
        assert_eq!(veil, None, "art that fills its picture needs no black");
        assert_eq!(super::backdrop_layers(None), (None, Some([120, 170])));
    }

    /// A cover with see-through parts shows the window through them, and
    /// only black over the whole view darkens that. So it is the art at 180
    /// under the two blacks as one, which leaves the art as dark as before.
    #[test]
    fn a_see_through_cover_keeps_the_black_over_it() {
        let (tint, veil) = super::backdrop_layers(Some(false));
        assert_eq!(tint, Some([180, 180]));
        assert_eq!(veil, Some([120, 170]));
        let under = |veil: u8| (180.0 * (1.0 - f32::from(veil) / 255.0)).round() as u8;
        let (whole, _) = super::backdrop_layers(Some(true));
        assert_eq!(whole, Some([under(120), under(170)]));
    }

    #[test]
    fn fullscreen_backdrop_prefers_small_art_with_large_art_as_fallback() {
        let small = "small".to_string();
        let large = "large".to_string();
        assert_eq!(
            preferred_backdrop_art(Some(small.clone()), Some(large.clone())),
            Some(small)
        );
        assert_eq!(
            preferred_backdrop_art(None, Some(large.clone())),
            Some(large)
        );
        assert_eq!(preferred_backdrop_art(None, None), None);
    }

    #[test]
    fn a_sung_line_fills_at_singing_pace_until_the_next_line() {
        let line = |at_ms, text: &str| crate::lyrics::Line { at_ms, text: text.into(), word_ms: Vec::new(), sub: None, ..Default::default() };
        let lyrics = crate::lyrics::Lyrics {
            // Five words take 2050 ms; the next line comes sooner or later.
            lines: vec![
                line(Some(1000), "one two three four five"),
                line(Some(2000), "one two three four five"),
                line(Some(9000), "x"),
            ],
            synced: true,
            instrumental: false,
            ..Default::default()
        };
        assert_eq!(super::line_progress(&lyrics, 0, 500), Some(0.0));
        assert_eq!(super::line_progress(&lyrics, 0, 1500), Some(0.5)); // cut short by the next line
        assert_eq!(super::line_progress(&lyrics, 1, 3025), Some(0.5)); // paced by its five words
        assert_eq!(super::line_progress(&lyrics, 1, 8000), Some(1.0));
        assert_eq!(super::line_progress(&lyrics, 2, 9365), Some(0.5)); // last line, one word
    }

    #[test]
    fn fullscreen_content_width_never_inverts_a_narrow_viewport() {
        for viewport_width in [0.0, 24.0, 47.0, 48.0, 64.0, 760.0, 2_000.0] {
            let width = fullscreen_content_width(viewport_width);
            assert!(width >= 0.0);
            assert!(width <= (viewport_width - 48.0).max(0.0));
        }
        assert_eq!(fullscreen_content_width(47.0), 0.0);
        assert_eq!(fullscreen_content_width(2_000.0), 960.0);
    }

    /// A white picture ends up as dark as the dimmed art, and full white
    /// words on it above WCAG's 7:1.
    #[test]
    fn white_is_dimmed_until_the_words_read_on_it() {
        let dim = super::backdrop_dim(1.0);
        let linear = |value: f32| ((value + 0.055) / 1.055).powf(2.4);
        let contrast = 1.05 / (linear(dim) + 0.05);
        assert!(contrast >= 7.0, "{contrast}");
    }

    #[test]
    fn a_dark_picture_is_dimmed_less_but_never_left_alone() {
        assert!(super::backdrop_dim(0.1) > super::backdrop_dim(1.0));
        assert!(super::backdrop_dim(0.0) <= 0.32);
    }

    #[test]
    fn enhanced_lrc_words_drive_the_fill_and_gaps_show_dots() {
        let lines = crate::lyrics::parse_lrc("[00:01.00]<00:01.00>Can <00:02.00>you <00:03.00>tell\n[00:10.00]next");
        assert_eq!(lines[0].text, "Can you tell");
        assert_eq!(lines[0].word_ms, vec![1000, 2000, 3000]);
        assert!(lines[1].word_ms.is_empty());
        let lyrics = crate::lyrics::Lyrics { lines, synced: true, instrumental: false, ..Default::default() };
        // "Can " is 4 of 13 characters and ends at the second word.
        let half_first = super::line_progress(&lyrics, 0, 1500).unwrap();
        assert!((half_first - 2.0 / 13.0).abs() < 1e-4, "{half_first}");
        assert_eq!(super::line_progress(&lyrics, 0, 2000), Some(4.0 / 13.0));
        // Three words are sung by 2390 ms; the next line is at 10 s.
        assert!(super::interlude(&lyrics, 0, 2000).is_none());
        assert!(super::interlude(&lyrics, 0, 6000).is_some());
        assert!(crate::lyrics::parse_lrc("[00:01.00]a <b> c")[0].word_ms.is_empty());
    }
}
