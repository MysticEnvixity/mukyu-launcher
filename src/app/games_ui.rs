use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer, VecModel};

use super::{cover_art, ctx, post, Ctx, ACCENT, NEUTRAL};
use crate::filepicker::{self, Picked};
use crate::games::{self, CustomGame, GameConfig, GameEntry, LaunchError, GAMES};
use crate::onecc;
use crate::platform::{self, GameProcess};
use crate::theme::LibraryView;
use crate::{AddGameApi, GameCardData, GameSettingsApi, GamesApi, LibraryMode, LibrarySort, LibraryType, Theme};

const COVER_FILTER: &[&str] = &["*.png", "*.jpg", "*.jpeg", "*.webp", "*.bmp", "*.gif"];

pub struct Running {
    proc: GameProcess,
    key: String,
    title: String,
    proton: bool,
    lines: Arc<Mutex<Vec<String>>>,
    reported: bool,
}

/// One card in the library: a built-in game or a player-added custom game.
#[derive(Clone)]
struct CardInfo {
    key: String,
    title: String,
    /// Cover image on disk (asset for built-in games, copied file for custom).
    cover: Option<PathBuf>,
    /// `Some(id)` for custom games, `None` for built-in games.
    custom_id: Option<String>,
    category: games::GameCategory,
}

#[derive(Default)]
pub struct GamesState {
    pub config: GameConfig,
    last_picker_dir: Option<PathBuf>,
    running: Option<Running>,
    /// Every game, indexed like `infos`. Source of truth for card updates.
    all: Option<ModelRc<GameCardData>>,
    /// Only the games currently visible in the library.
    cards: Option<ModelRc<GameCardData>>,
    /// Visible card index -> index into `infos`.
    visible: Vec<usize>,
    /// Lowercased search text from the library search box.
    query: String,
    timers: Vec<slint::Timer>,
    runner_ids: Vec<String>,
    /// Built-in games followed by custom games.
    infos: Vec<CardInfo>,
    custom: Vec<CustomGame>,
    /// True while a file chooser for the add-game form or a cover change is open.
    add_picker_open: bool,
    /// Key of the game shown by the last random pick, so "Roll again" avoids it.
    last_random: Option<String>,
    covers_loaded: bool,
    grid_scale: f32,
    /// Grid column count reported by the library view, used for layout metadata.
    grid_cols: usize,
}

fn build_infos(custom: &[CustomGame]) -> Vec<CardInfo> {
    let mut infos: Vec<CardInfo> = GAMES
        .iter()
        .map(|g| CardInfo {
            key: g.key.to_string(),
            title: g.title.to_string(),
            cover: Some(crate::paths::cover_path(g.cover)),
            custom_id: None,
            category: games::category(g.key),
        })
        .collect();
    for g in custom {
        let cover = if g.cover.is_empty() { None } else { Some(games::custom_cover_path(&g.cover)) };
        infos.push(CardInfo {
            key: games::custom_game_key(&g.id),
            title: g.title.clone(),
            cover,
            custom_id: Some(g.id.clone()),
            category: g.category,
        });
    }
    infos
}

fn card_info(c: &Ctx, i: usize) -> Option<CardInfo> {
    c.games.borrow().infos.get(i).cloned()
}

fn make_row(info: &CardInfo, config: &GameConfig, tracker: &onecc::OneccSave, icon_dir: &Path) -> GameCardData {
    let (clears, clear_total) = match &info.custom_id {
        Some(_) => (0, 0),
        None => clears_for(tracker, &info.key),
    };
    let icon = match &info.custom_id {
        Some(_) => info
            .cover
            .as_ref()
            .and_then(|p| decode_scaled(p, 96))
            .map(|icon| to_pixels(&icon).into_image())
            .unwrap_or_default(),
        None => decode_scaled(&icon_dir.join(format!("{}.png", info.key)), 32)
            .map(|icon| to_pixels(&icon).into_image())
            .unwrap_or_default(),
    };
    GameCardData {
        key: info.key.clone().into(),
        title: info.title.clone().into(),
        icon,
        cover: Image::default(),
        grid_cover: Image::default(),
        gray: Image::default(),
        loaded: false,
        has_exe: config.get(&info.key).map_or(false, GameEntry::exe_exists),
        hidden: false,
        clears,
        clear_total,
        category: info.category.index(),
        favorite: false,
        last_played: "Never".into(),
        group_label: "".into(),
        group_level: 0,
        headers_before: 0,
        grid_row: 0,
        grid_col: 0,
    }
}

impl GamesState {
    fn picker_start_dir(&self, key: &str) -> Option<&Path> {
        self.config
            .get(key)
            .and_then(|entry| entry.exe.as_deref())
            .and_then(|exe| Path::new(exe).parent())
            .filter(|dir| dir.is_dir())
            .or_else(|| self.last_picker_dir.as_deref().filter(|dir| dir.is_dir()))
    }
}

fn picker_directory_file() -> PathBuf {
    crate::paths::config_dir().join("game_picker_directory.json")
}

const COVER_PX: u32 = 350;
const GRID_COVER: (u32, u32) = (186, 184);

pub enum Pixels {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Rgba(SharedPixelBuffer<Rgba8Pixel>),
}

impl Pixels {
    pub fn into_image(self) -> Image {
        match self {
            Pixels::Rgb(pixels) => Image::from_rgb8(pixels),
            Pixels::Rgba(pixels) => Image::from_rgba8(pixels),
        }
    }
}

pub fn decode_scaled(path: &Path, max_short: u32) -> Option<image::RgbaImage> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    let ratio = (max_short as f64 / w.min(h) as f64).min(1.0);
    let img = if ratio < 1.0 {
        img.resize_exact(((w as f64 * ratio).round() as u32).max(1), ((h as f64 * ratio).round() as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        img
    };
    Some(img.to_rgba8())
}

pub fn to_pixels(img: &image::RgbaImage) -> Pixels {
    let (width, height) = img.dimensions();
    if img.pixels().all(|p| p.0[3] == u8::MAX) {
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        for (dst, src) in pixels.make_mut_bytes().chunks_exact_mut(3).zip(img.as_raw().chunks_exact(4)) {
            dst.copy_from_slice(&src[..3]);
        }
        Pixels::Rgb(pixels)
    } else {
        Pixels::Rgba(SharedPixelBuffer::clone_from_slice(img.as_raw(), width, height))
    }
}

fn grayscale(bytes: &mut [u8], channels: usize) {
    for p in bytes.chunks_exact_mut(channels) {
        let (r, g, b) = (p[0], p[1], p[2]);
        let l = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        let m = |c: u8| ((c as f32 * 0.15 + l * 0.85) * 0.8).round().clamp(0.0, 255.0) as u8;
        p[0] = m(r);
        p[1] = m(g);
        p[2] = m(b);
    }
}

fn gray_of(color: &Image) -> Image {
    if let Some(mut pixels) = color.to_rgb8() {
        grayscale(pixels.make_mut_bytes(), 3);
        Image::from_rgb8(pixels)
    } else if let Some(mut pixels) = color.to_rgba8() {
        grayscale(pixels.make_mut_bytes(), 4);
        Image::from_rgba8(pixels)
    } else {
        Image::default()
    }
}

fn gray_source(row: &GameCardData) -> &Image {
    if row.grid_cover.size().width > 0 { &row.grid_cover } else { &row.cover }
}

fn grid_shown(c: &Ctx) -> bool {
    matches!(c.theme.borrow().library_view, LibraryView::Grid)
}

fn software_rendering(c: &Ctx) -> bool {
    c.app.global::<Theme>().get_software_rendering()
}

fn ensure_gray(c: &Ctx, row: &mut GameCardData) {
    if software_rendering(c) && row.grid_cover.size().width == 0 {
        return;
    }
    if !row.has_exe && row.loaded && row.gray.size().width == 0 && grid_shown(c) {
        row.gray = gray_of(gray_source(row));
    }
}

fn fill_grays(c: &Ctx) {
    let m = cards(c);
    for i in 0..m.row_count() {
        let Some(row) = m.row_data(i) else { continue };
        if !row.has_exe && row.loaded && row.gray.size().width == 0 {
            super::update_row(&m, i, |row| ensure_gray(c, row));
        }
    }
}

pub fn load_covers(c: &Ctx) {
    let software = software_rendering(c);
    let grid_view = grid_shown(c);
    let scale = c.app.window().scale_factor();
    let (full, grid) = {
        let mut g = c.games.borrow_mut();
        let full = (!software || !grid_view) && !g.covers_loaded;
        let grid = software && grid_view && scale > g.grid_scale;
        g.covers_loaded |= full;
        if grid {
            g.grid_scale = scale;
        }
        (full, grid)
    };
    if !full && !grid {
        return;
    }
    let all = all_cards(c);
    let jobs: Arc<Vec<(usize, PathBuf, bool)>> = Arc::new(
        c.games
            .borrow()
            .infos
            .iter()
            .enumerate()
            .filter_map(|(i, info)| {
                let path = info.cover.as_ref()?;
                if !path.is_file() {
                    return None;
                }
                let need_gray = grid_view && !all.row_data(i).map_or(false, |row| row.has_exe);
                Some((i, path.clone(), need_gray))
            })
            .collect(),
    );
    if jobs.is_empty() {
        return;
    }
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..4.min(jobs.len()) {
        let jobs = jobs.clone();
        let next = next.clone();
        std::thread::Builder::new()
            .name("cover-loader".into())
            .spawn(move || loop {
                let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((i, path, need_gray)) = jobs.get(j) else { break };
                let (i, path, need_gray) = (*i, path.clone(), *need_gray);
                let Some(mut img) = decode_scaled(&path, COVER_PX) else { continue };
                if grid {
                    img = cover_art::crop_to_fit(img, GRID_COVER.0, GRID_COVER.1);
                    img = cover_art::shrink_to_scale(img, GRID_COVER.0, GRID_COVER.1, scale);
                }
                let color = to_pixels(&img);
                let gray = need_gray.then(|| {
                    grayscale(&mut img, 4);
                    to_pixels(&img)
                });
                drop(img);
                post(move |c| {
                    if grid && c.games.borrow().grid_scale != scale {
                        return;
                    }
                    super::update_row(&all_cards(c), i, |row| {
                        if grid {
                            row.grid_cover = color.into_image();
                        } else {
                            row.cover = color.into_image();
                        }
                        if let Some(gray) = gray {
                            row.gray = gray.into_image();
                        }
                        row.loaded = true;
                        ensure_gray(c, row);
                    });
                    publish_card(c, i);
                });
            })
            .ok();
    }
}

fn refresh_any_unset(c: &Ctx) {
    let m = cards(c);
    let any = (0..m.row_count()).any(|i| m.row_data(i).map_or(false, |r| !r.has_exe));
    c.app.global::<GamesApi>().set_any_unset(any);
}

fn all_cards(c: &Ctx) -> ModelRc<GameCardData> {
    c.games.borrow().all.clone().expect("cards model")
}

fn cards(c: &Ctx) -> ModelRc<GameCardData> {
    c.games.borrow().cards.clone().expect("cards model")
}

fn game_index(c: &Ctx, visible: usize) -> Option<usize> {
    c.games.borrow().visible.get(visible).copied()
}

fn is_hidden(keys: &[String], key: &str) -> bool {
    keys.iter().any(|k| k == key)
}

/// (cleared cells, total cells) for a game's row in the clear tracker.
fn clears_for(tracker: &onecc::OneccSave, key: &str) -> (i32, i32) {
    match onecc::table(key) {
        Some(table) => (
            tracker.cleared_count(key) as i32,
            (table.shots.len() * table.difficulties.len()) as i32,
        ),
        None => (0, 0),
    }
}

/// Refreshes the per-card clear counters after the tracker was edited.
pub fn refresh_clears(c: &Ctx) {
    let tracker = onecc::OneccSave::load();
    let Some(all) = c.games.borrow().all.clone() else { return };
    let infos = c.games.borrow().infos.clone();
    let mut changed = false;
    for (i, g) in infos.iter().enumerate() {
        let (clears, clear_total) = if g.custom_id.is_some() { (0, 0) } else { clears_for(&tracker, &g.key) };
        let Some(row) = all.row_data(i) else { continue };
        if row.clears != clears || row.clear_total != clear_total {
            super::update_row(&all, i, |row| {
                row.clears = clears;
                row.clear_total = clear_total;
            });
            changed = true;
        }
    }
    if changed {
        rebuild_cards(c);
    }
}

/// Copies a freshly updated full-list row into the visible list, if that game
/// is currently shown. Grid layout fields stay on the visible copy.
fn publish_card(c: &Ctx, game: usize) {
    let state = c.games.borrow();
    let Some(pos) = state.visible.iter().position(|&g| g == game) else { return };
    let (Some(all), Some(cards)) = (state.all.as_ref(), state.cards.as_ref()) else { return };
    if let Some(mut row) = all.row_data(game) {
        if let Some(prev) = cards.row_data(pos) {
            row.group_label = prev.group_label;
            row.group_level = prev.group_level;
            row.headers_before = prev.headers_before;
            row.grid_row = prev.grid_row;
            row.grid_col = prev.grid_col;
        }
        cards.set_row_data(pos, row);
    }
}

fn is_favorite(keys: &[String], key: &str) -> bool {
    keys.iter().any(|k| k == key)
}

/// Fills the grid position and category heading fields on the shown cards.
/// `headings` is true for the Game type sort, where each type starts a new
/// row and gets a heading.
fn apply_layout(matched: &mut [(usize, GameCardData)], cols: usize, headings: bool) -> (i32, i32) {
    let cols = cols.max(1);
    if headings {
        let mut index = 0usize;
        let mut group = 0i32;
        let mut row_cursor = 0usize;
        while index < matched.len() {
            let category = matched[index].1.category;
            let start = index;
            while index < matched.len() && matched[index].1.category == category {
                index += 1;
            }
            let count = index - start;
            group += 1;
            let label = games::GameCategory::from_index(category).label();
            for local in 0..count {
                let row = &mut matched[start + local].1;
                row.group_label = if local == 0 { label.into() } else { "".into() };
                row.group_level = group;
                row.headers_before = group;
                row.grid_row = (row_cursor + local / cols) as i32;
                row.grid_col = (local % cols) as i32;
            }
            row_cursor += (count + cols - 1) / cols;
        }
        (row_cursor as i32, group)
    } else {
        for (i, (_, row)) in matched.iter_mut().enumerate() {
            row.group_label = "".into();
            row.group_level = 0;
            row.headers_before = 0;
            row.grid_row = (i / cols) as i32;
            row.grid_col = (i % cols) as i32;
        }
        (((matched.len() + cols - 1) / cols) as i32, 0)
    }
}

/// Rebuilds the exposed card list from the library search, filters, hidden
/// games, favorites, sort choice and layout columns.
pub(super) fn rebuild_cards(c: &Ctx) {
    let (
        hidden,
        show,
        sort,
        type_filter,
        only_installed,
        favorites_only,
        not_played_only,
        hide_completed,
        show_headings,
        favorites,
        last_played,
    ) = {
        let theme = c.theme.borrow();
        (
            theme.hidden_games.clone(),
            theme.show_hidden_games,
            theme.library_sort,
            theme.library_type_filter,
            theme.library_only_installed,
            theme.library_favorites_only,
            theme.library_not_played_only,
            theme.library_hide_completed,
            theme.show_group_headings,
            theme.favorites.clone(),
            theme.last_played.clone(),
        )
    };
    let query = c.games.borrow().query.clone();
    let cols = c.games.borrow().grid_cols.max(1);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (exposed, visible, layout_rows, layout_groups) = {
        let state = c.games.borrow();
        let Some(all) = state.all.as_ref() else { return };
        let mut matched: Vec<(usize, GameCardData)> = Vec::new();
        for i in 0..all.row_count() {
            let Some(mut row) = all.row_data(i) else { continue };
            let hidden_row = is_hidden(&hidden, &row.key);
            let favorite_row = is_favorite(&favorites, &row.key);
            let played_at = last_played.get(row.key.as_str()).copied();
            let played_row = played_at.map_or_else(|| "Never".to_string(), |t| format_last_played(now, t));
            let completed_row = row.clear_total > 0 && row.clears >= row.clear_total;
            let category_row = state.infos.get(i).map_or(row.category, |info| info.category.index());
            let changed = row.hidden != hidden_row
                || row.favorite != favorite_row
                || row.category != category_row
                || row.last_played.to_string() != played_row;
            if changed {
                row.hidden = hidden_row;
                row.favorite = favorite_row;
                row.category = category_row;
                row.last_played = played_row.into();
                all.set_row_data(i, row.clone());
            }
            let matches = (query.is_empty()
                || row.title.to_lowercase().contains(&query)
                || row.key.to_lowercase().contains(&query))
                && type_filter.matches(games::GameCategory::from_index(row.category))
                && (!only_installed || row.has_exe)
                && (!favorites_only || favorite_row)
                && (!not_played_only || played_at.is_none())
                && (!hide_completed || !completed_row);
            if (show || !hidden_row) && matches {
                matched.push((i, row));
            }
        }
        match sort {
            crate::theme::LibrarySort::Release => {}
            crate::theme::LibrarySort::Category => matched.sort_by_key(|(i, row)| (row.category, *i)),
            crate::theme::LibrarySort::Favorites => matched.sort_by_key(|(i, row)| (!row.favorite, *i)),
            crate::theme::LibrarySort::Recent => matched.sort_by(|(ia, ra), (ib, rb)| {
                let ta = last_played.get(ra.key.as_str()).copied();
                let tb = last_played.get(rb.key.as_str()).copied();
                match (ta, tb) {
                    (Some(a), Some(b)) => b.cmp(&a).then(ia.cmp(ib)),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => ia.cmp(ib),
                }
            }),
        }
        let headings = sort == crate::theme::LibrarySort::Category && show_headings;
        let (layout_rows, layout_groups) = apply_layout(&mut matched, cols, headings);
        let visible = matched.iter().map(|(i, _)| *i).collect();
        let rows: Vec<GameCardData> = matched.into_iter().map(|(_, row)| row).collect();
        (ModelRc::new(VecModel::from(rows)), visible, layout_rows, layout_groups)
    };
    {
        let mut state = c.games.borrow_mut();
        state.cards = Some(exposed.clone());
        state.visible = visible;
    }
    let api = c.app.global::<GamesApi>();
    api.set_cards(exposed);
    api.set_show_hidden(show);
    api.set_hidden_count(hidden.len() as i32);
    api.set_layout_rows(layout_rows);
    api.set_layout_groups(layout_groups);
    api.set_cards_generation(api.get_cards_generation() + 1);
    refresh_any_unset(c);
}

/// Short text for the last launch time shown in game details.
fn format_last_played(now: i64, then: i64) -> String {
    let diff = (now - then).max(0);
    if diff < 60 {
        "Just now".into()
    } else if diff < 3600 {
        format!("{} min ago", diff / 60)
    } else if diff < 86400 {
        format!("{} h ago", diff / 3600)
    } else if diff < 86400 * 7 {
        let days = diff / 86400;
        if days == 1 { "1 day ago".into() } else { format!("{days} days ago") }
    } else {
        chrono::DateTime::from_timestamp(then, 0)
            .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| format!("{} days ago", diff / 86400))
    }
}

/// Moves the grid selection by one step. Groups with headings start on new
/// rows, so arrow keys follow the visible grid position, not the flat index.
fn navigate_grid(c: &Ctx, current: i32, dx: i32, dy: i32) -> i32 {
    let Some(cards) = c.games.borrow().cards.clone() else { return current };
    let count = cards.row_count();
    if count == 0 {
        return current;
    }
    let current = current.clamp(0, count as i32 - 1) as usize;
    let Some(cur) = cards.row_data(current) else { return current as i32 };
    if dx != 0 {
        let target = cur.grid_col + dx;
        let mut best: Option<(usize, i32)> = None;
        for i in 0..count {
            let Some(card) = cards.row_data(i) else { continue };
            if card.grid_row != cur.grid_row {
                continue;
            }
            if card.grid_col == target {
                return i as i32;
            }
            let distance = (card.grid_col - target).abs();
            if best.map_or(true, |(_, d)| distance < d) {
                best = Some((i, distance));
            }
        }
        return best.map_or(current as i32, |(i, _)| i as i32);
    }
    if dy != 0 {
        let target = cur.grid_row + dy;
        let mut best: Option<(usize, i32)> = None;
        for i in 0..count {
            let Some(card) = cards.row_data(i) else { continue };
            if card.grid_row != target {
                continue;
            }
            if card.grid_col == cur.grid_col {
                return i as i32;
            }
            let score = if card.grid_col < cur.grid_col { cur.grid_col - card.grid_col } else { 1000 + card.grid_col };
            if best.map_or(true, |(_, s)| score < s) {
                best = Some((i, score));
            }
        }
        return best.map_or(current as i32, |(i, _)| i as i32);
    }
    current as i32
}

/// Adds or removes a game from favorites, updates its card and rebuilds the
/// library order. Returns the new favorite state.
fn toggle_favorite_key(c: &Rc<Ctx>, key: &str) -> bool {
    let favorite = {
        let mut theme = c.theme.borrow_mut();
        let pos = theme.favorites.iter().position(|k| k == key);
        let favorite = pos.is_none();
        if let Some(pos) = pos {
            theme.favorites.remove(pos);
        } else {
            theme.favorites.push(key.to_string());
        }
        theme.save();
        favorite
    };
    if let Some(all) = c.games.borrow().all.clone() {
        if let Some(i) = index_of(c, key) {
            super::update_row(&all, i, |row| row.favorite = favorite);
        }
    }
    rebuild_cards(c);
    let games = c.app.global::<GamesApi>();
    if games.get_settings_open() && games.get_settings_key() == slint::SharedString::from(key) {
        c.app.global::<GameSettingsApi>().set_favorite(favorite);
    }
    favorite
}

fn index_of(c: &Ctx, key: &str) -> Option<usize> {
    c.games.borrow().infos.iter().position(|g| g.key == key)
}

/// Load cover images for the given (card index, image file) pairs on
/// background threads and put them into the cards.
fn spawn_cover_loads(c: &Ctx, jobs: Vec<(usize, PathBuf)>) {
    if jobs.is_empty() {
        return;
    }
    let software = software_rendering(c);
    let scale = c.app.window().scale_factor();
    let all = all_cards(c);
    let jobs: Arc<Vec<(usize, PathBuf, bool)>> = Arc::new(
        jobs.into_iter()
            .map(|(i, path)| {
                let need_gray = !all.row_data(i).map_or(false, |row| row.has_exe);
                (i, path, need_gray)
            })
            .collect(),
    );
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..4.min(jobs.len()) {
        let jobs = jobs.clone();
        let next = next.clone();
        std::thread::Builder::new()
            .name("cover-loader".into())
            .spawn(move || loop {
                let j = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((i, path, need_gray)) = jobs.get(j) else { break };
                let (i, path, need_gray) = (*i, path.clone(), *need_gray);
                let Some(img) = decode_scaled(&path, COVER_PX) else { continue };
                let color = to_pixels(&img);
                let gray = need_gray.then(|| {
                    let mut gray_img = img.clone();
                    grayscale(&mut gray_img, 4);
                    to_pixels(&gray_img)
                });
                let grid = software.then(|| {
                    let mut grid_img = cover_art::crop_to_fit(img.clone(), GRID_COVER.0, GRID_COVER.1);
                    grid_img = cover_art::shrink_to_scale(grid_img, GRID_COVER.0, GRID_COVER.1, scale);
                    to_pixels(&grid_img)
                });
                drop(img);
                post(move |c| {
                    super::update_row(&all_cards(c), i, |row| {
                        row.cover = color.into_image();
                        row.grid_cover = grid.map(Pixels::into_image).unwrap_or_default();
                        row.gray = gray.map(Pixels::into_image).unwrap_or_default();
                        row.loaded = true;
                        ensure_gray(c, row);
                    });
                    publish_card(c, i);
                });
            })
            .ok();
    }
}

pub fn setup(c: &Rc<Ctx>) {
    let config = games::load_config();
    let tracker = onecc::OneccSave::load();
    let icon_dir = crate::paths::assets_dir().join("game_icons");
    let custom = games::load_custom_games();
    let infos = build_infos(&custom);
    let data: Vec<GameCardData> = infos
        .iter()
        .map(|info| make_row(info, &config, &tracker, &icon_dir))
        .collect();
    let model = ModelRc::new(VecModel::from(data));
    {
        let mut g = c.games.borrow_mut();
        g.config = config;
        g.last_picker_dir = crate::util::read_json(&picker_directory_file());
        g.all = Some(model);
        g.infos = infos.clone();
        g.custom = custom;
    }
    let api = c.app.global::<GamesApi>();
    c.games.borrow_mut().grid_cols = api.get_grid_columns().max(1) as usize;
    api.set_initial_library_mode(match c.theme.borrow().library_view {
        LibraryView::Grid => LibraryMode::Grid,
        LibraryView::Split => LibraryMode::Split,
        LibraryView::Carousel => LibraryMode::Carousel,
    });
    api.on_library_mode_changed(|mode| {
        let c = ctx();
        {
            let mut settings = c.theme.borrow_mut();
            settings.library_view = match mode {
                LibraryMode::Grid => LibraryView::Grid,
                LibraryMode::Split => LibraryView::Split,
                LibraryMode::Carousel => LibraryView::Carousel,
            };
            settings.save();
        }
        load_covers(&c);
        fill_grays(&c);
    });
    api.set_sort(match c.theme.borrow().library_sort {
        crate::theme::LibrarySort::Release => LibrarySort::Release,
        crate::theme::LibrarySort::Category => LibrarySort::Category,
        crate::theme::LibrarySort::Favorites => LibrarySort::Favorites,
        crate::theme::LibrarySort::Recent => LibrarySort::Recent,
    });
    api.on_sort_changed(|sort| {
        let c = ctx();
        {
            let mut settings = c.theme.borrow_mut();
            settings.library_sort = match sort {
                LibrarySort::Release => crate::theme::LibrarySort::Release,
                LibrarySort::Category => crate::theme::LibrarySort::Category,
                LibrarySort::Favorites => crate::theme::LibrarySort::Favorites,
                LibrarySort::Recent => crate::theme::LibrarySort::Recent,
            };
            settings.save();
        }
        rebuild_cards(&c);
    });
    api.set_type_filter(match c.theme.borrow().library_type_filter {
        crate::theme::LibraryTypeFilter::All => LibraryType::All,
        crate::theme::LibraryTypeFilter::Mainline => LibraryType::Mainline,
        crate::theme::LibraryTypeFilter::Fighting => LibraryType::Fighting,
        crate::theme::LibraryTypeFilter::Spinoff => LibraryType::Spinoff,
        crate::theme::LibraryTypeFilter::Fangame => LibraryType::Fangame,
    });
    api.set_only_installed(c.theme.borrow().library_only_installed);
    api.set_favorites_only(c.theme.borrow().library_favorites_only);
    api.set_not_played_only(c.theme.borrow().library_not_played_only);
    api.set_hide_completed(c.theme.borrow().library_hide_completed);
    api.on_type_filter_changed(|filter| {
        let c = ctx();
        c.app.global::<GamesApi>().set_type_filter(filter);
        {
            let mut settings = c.theme.borrow_mut();
            settings.library_type_filter = match filter {
                LibraryType::All => crate::theme::LibraryTypeFilter::All,
                LibraryType::Mainline => crate::theme::LibraryTypeFilter::Mainline,
                LibraryType::Fighting => crate::theme::LibraryTypeFilter::Fighting,
                LibraryType::Spinoff => crate::theme::LibraryTypeFilter::Spinoff,
                LibraryType::Fangame => crate::theme::LibraryTypeFilter::Fangame,
            };
            settings.save();
        }
        rebuild_cards(&c);
    });
    api.on_toggle_only_installed(|| {
        let c = ctx();
        let on = {
            let mut settings = c.theme.borrow_mut();
            settings.library_only_installed = !settings.library_only_installed;
            settings.save();
            settings.library_only_installed
        };
        c.app.global::<GamesApi>().set_only_installed(on);
        rebuild_cards(&c);
    });
    api.on_toggle_favorites_only(|| {
        let c = ctx();
        let on = {
            let mut settings = c.theme.borrow_mut();
            settings.library_favorites_only = !settings.library_favorites_only;
            settings.save();
            settings.library_favorites_only
        };
        c.app.global::<GamesApi>().set_favorites_only(on);
        rebuild_cards(&c);
    });
    api.on_toggle_not_played_only(|| {
        let c = ctx();
        let on = {
            let mut settings = c.theme.borrow_mut();
            settings.library_not_played_only = !settings.library_not_played_only;
            settings.save();
            settings.library_not_played_only
        };
        c.app.global::<GamesApi>().set_not_played_only(on);
        rebuild_cards(&c);
    });
    api.on_toggle_hide_completed(|| {
        let c = ctx();
        let on = {
            let mut settings = c.theme.borrow_mut();
            settings.library_hide_completed = !settings.library_hide_completed;
            settings.save();
            settings.library_hide_completed
        };
        c.app.global::<GamesApi>().set_hide_completed(on);
        rebuild_cards(&c);
    });
    api.on_grid_columns_changed(|cols| {
        let c = ctx();
        let cols = cols.max(1) as usize;
        let changed = {
            let mut g = c.games.borrow_mut();
            let old = g.grid_cols;
            g.grid_cols = cols;
            old != cols
        };
        if changed {
            rebuild_cards(&c);
        }
    });
    api.on_toggle_favorite(|i| {
        let c = ctx();
        let Some(g) = game_index(&c, i.max(0) as usize) else { return };
        let Some(info) = card_info(&c, g) else { return };
        toggle_favorite_key(&c, &info.key);
    });
    api.on_navigate_grid(|current, dx, dy| navigate_grid(&ctx(), current, dx, dy));
    let settings = c.app.global::<GameSettingsApi>();
    settings.set_windows(cfg!(windows));
    if cfg!(target_os = "linux") && !games::NO_GE_PROTON {
        let _ = std::fs::create_dir_all(games::runner_directory());
    }
    settings.set_ge_available(games::MANAGED_AVAILABLE);
    settings.set_managed_runner(games::MANAGED_NAME.into());
    rebuild_cards(c);

    if software_rendering(c) {
        super::after(0, || load_covers(&ctx()));
    } else {
        load_covers(c);
    }

    api.on_card_clicked(|i| {
        let c = ctx();
        let Some(g) = game_index(&c, i as usize) else { return };
        let Some(info) = card_info(&c, g) else { return };
        let entry = c.games.borrow().config.get(&info.key).cloned().unwrap_or_default();
        if entry.exe_exists() {
            launch(&c, g);
        } else {
            prompt_for_exe(&c, g);
        }
    });
    api.on_open_settings(|i| {
        let c = ctx();
        if let Some(g) = game_index(&c, i as usize) {
            open_settings(&c, g);
        }
    });
    api.on_toggle_show_hidden(|| {
        let c = ctx();
        {
            let mut theme = c.theme.borrow_mut();
            theme.show_hidden_games = !theme.show_hidden_games;
            theme.save();
        }
        rebuild_cards(&c);
    });
    api.on_search_changed(|query| {
        let c = ctx();
        c.app.global::<GamesApi>().set_search(query.clone());
        c.games.borrow_mut().query = query.trim().to_lowercase();
        rebuild_cards(&c);
    });
    api.on_unhide_all(|| {
        let c = ctx();
        {
            let mut theme = c.theme.borrow_mut();
            if !theme.hidden_games.is_empty() {
                theme.hidden_games.clear();
                theme.save();
            }
        }
        if let Some(all) = c.games.borrow().all.clone() {
            for i in 0..all.row_count() {
                let Some(mut row) = all.row_data(i) else { continue };
                if row.hidden {
                    row.hidden = false;
                    all.set_row_data(i, row);
                }
            }
        }
        rebuild_cards(&c);
        if c.app.global::<GamesApi>().get_settings_open() {
            c.app.global::<GameSettingsApi>().set_hidden(false);
        }
    });
    settings.on_close(|| close_settings(&ctx()));
    settings.on_runner_changed(|i| {
        let c = ctx();
        persist(&c);
        let picked = c.games.borrow().runner_ids.get(i as usize).cloned().unwrap_or_default();
        if picked == games::MANAGED_RUNNER && !games::managed_installed() {
            c.app.global::<GameSettingsApi>().set_ge_status(format!("{} is not installed yet.", games::MANAGED_NAME).into());
        }
    });
    settings.on_options_committed(|_| persist(&ctx()));
    settings.on_change_exe(|| {
        let c = ctx();
        let i = c.app.global::<GamesApi>().get_settings_index();
        if i < 0 {
            return;
        }
        persist(&c);
        prompt_for_exe(&c, i as usize);
    });
    settings.on_remove_exe(|| {
        let c = ctx();
        let i = c.app.global::<GamesApi>().get_settings_index();
        if i < 0 {
            return;
        }
        let Some(info) = card_info(&c, i as usize) else { return };
        let key = info.key;
        {
            let mut g = c.games.borrow_mut();
            let entry = g.config.entry(key.clone()).or_default();
            entry.exe = None;
            if games::is_pc98(&key) {
                entry.runner = "dosbox-x".into();
            }
            games::save_config(&g.config);
        }
        super::update_row(&all_cards(&c), i as usize, |r| {
            r.has_exe = false;
            ensure_gray(&c, r);
        });
        rebuild_cards(&c);
        let settings = c.app.global::<GameSettingsApi>();
        settings.set_exe_set(false);
        settings.set_exe_exists(false);
        super::music_ui::config_changed(&c);
    });
    settings.on_download_ge(|| download_ge(&ctx()));
    settings.on_download_dosbox(|| {
        let c = ctx();
        c.app.global::<GameSettingsApi>().set_dosbox_status("Downloading DOSBox-X...".into());
        std::thread::spawn(|| {
            let result = games::install_dosbox(|text| post(move |c| c.app.global::<GameSettingsApi>().set_dosbox_status(text.into())));
            if let Err(e) = result {
                let text = format!("Install failed: {e}");
                post(move |c| c.app.global::<GameSettingsApi>().set_dosbox_status(text.into()));
            }
        });
    });
    settings.on_set_hidden(|hidden| {
        let c = ctx();
        let i = c.app.global::<GamesApi>().get_settings_index();
        let Some(info) = card_info(&c, i.max(0) as usize) else { return };
        {
            let mut theme = c.theme.borrow_mut();
            if hidden {
                if !theme.hidden_games.iter().any(|k| k == &info.key) {
                    theme.hidden_games.push(info.key.to_string());
                }
            } else {
                theme.hidden_games.retain(|k| k != &info.key);
            }
            theme.save();
        }
        if let Some(all) = c.games.borrow().all.as_ref() {
            if let Some(mut row) = all.row_data(i as usize) {
                row.hidden = hidden;
                all.set_row_data(i as usize, row);
            }
        }
        rebuild_cards(&c);
        if hidden {
            close_settings(&c);
        }
        c.app.global::<GameSettingsApi>().set_hidden(hidden);
    });
    settings.on_toggle_favorite(|| {
        let c = ctx();
        let i = c.app.global::<GamesApi>().get_settings_index();
        if i < 0 {
            return;
        }
        let Some(info) = card_info(&c, i as usize) else { return };
        toggle_favorite_key(&c, &info.key);
    });
    settings.on_set_category(|value| {
        let c = ctx();
        let i = c.app.global::<GamesApi>().get_settings_index();
        if i < 0 {
            return;
        }
        let Some(info) = card_info(&c, i as usize) else { return };
        let Some(id) = info.custom_id.clone() else { return };
        let category = games::GameCategory::from_index(value);
        {
            let mut g = c.games.borrow_mut();
            if let Some(custom) = g.custom.iter_mut().find(|game| game.id == id) {
                custom.category = category;
            }
            if let Some(entry) = g.infos.get_mut(i as usize) {
                entry.category = category;
            }
            games::save_custom_games(&g.custom);
        }
        if let Some(all) = c.games.borrow().all.clone() {
            super::update_row(&all, i as usize, |row| row.category = category.index());
        }
        rebuild_cards(&c);
        c.app.global::<GameSettingsApi>().set_category(category.index());
    });
    settings.on_open_folder(|| open_game_folder(&ctx()));
    settings.on_random_shot(|| random_shot_for_settings(&ctx()));
    settings.on_change_cover(|| change_custom_cover(&ctx()));
    settings.on_remove_custom(|| remove_custom_game(&ctx()));
    api.on_random_game(|| open_random_game(&ctx()));
    api.on_add_game(|| open_add_game(&ctx()));
    let add = c.app.global::<AddGameApi>();
    add.on_choose_cover(|| choose_add_cover(&ctx()));
    add.on_choose_exe(|| choose_add_exe(&ctx()));
    add.on_submit(|| submit_add_game(&ctx()));
    add.on_cancel(|| cancel_add_game(&ctx()));
    api.on_stop_game(|| {
        let c = ctx();
        let confirm = c.theme.borrow().confirm_stop_game;
        if confirm && running_alive(&c) {
            let title = c
                .games
                .borrow()
                .running
                .as_ref()
                .map(|r| r.title.clone())
                .unwrap_or_else(|| "the game".into());
            let c2 = c.clone();
            c.dialog(
                &format!("Stop {title}?"),
                "The running game will close.",
                &[("Stop game", ACCENT), ("Cancel", NEUTRAL)],
                1,
                Some(Box::new(move |choice| {
                    if choice == 0 {
                        stop_game(&c2);
                    }
                })),
            );
        } else {
            stop_game(&c);
        }
    });
}

fn picker_unavailable_text() -> &'static str {
    if cfg!(windows) {
        "The Windows file dialog could not be opened."
    } else {
        "Mukyu Launcher uses your desktop's file chooser. Install xdg-desktop-portal (with a backend for your desktop), or zenity / kdialog, and try again."
    }
}

fn ge_status_text() -> String {
    if games::managed_installed() {
        format!("{}: installed", games::MANAGED_NAME)
    } else {
        format!("{}: not downloaded", games::MANAGED_NAME)
    }
}

fn open_settings(c: &Rc<Ctx>, i: usize) {
    let Some(info) = card_info(c, i) else { return };
    let list = c.app.global::<GamesApi>();
    if list.get_settings_open() {
        return;
    }
    let entry = c.games.borrow().config.get(&info.key).cloned().unwrap_or_default();
    let api = c.app.global::<GameSettingsApi>();
    list.set_settings_index(i as i32);
    api.set_settings_title(info.title.clone().into());
    api.set_picker_error("".into());
    api.set_custom(info.custom_id.is_some());
    api.set_has_shots(onecc::shot_types(&info.key).is_some());
    let pc98 = entry.runner == "dosbox-x" || games::is_pc98(&info.key);
    api.set_pc98(pc98);
    let options = games::runner_options();
    let current = games::effective_runner(&entry.runner);
    let index = options.iter().position(|(id, _)| *id == current).unwrap_or(0);
    let mut items: Vec<crate::MenuItem> = options.iter().map(|(_, label)| crate::MenuItem { text: label.into(), enabled: true }).collect();
    if items.is_empty() {
        items.push(crate::MenuItem { text: "No runners installed".into(), enabled: false });
    }
    api.set_runner_items(ModelRc::new(VecModel::from(items)));
    api.set_runner(index as i32);
    c.games.borrow_mut().runner_ids = options.into_iter().map(|(id, _)| id).collect();
    if !api.get_ge_busy() {
        api.set_ge_status(ge_status_text().into());
        api.set_ge_progress_visible(false);
    }
    api.set_exe_set(entry.exe.as_deref().map_or(false, |e| !e.is_empty()));
    api.set_exe_exists(entry.exe_exists());
    api.set_hidden(c.theme.borrow().hidden_games.iter().any(|k| k == &info.key));
    api.set_favorite(is_favorite(&c.theme.borrow().favorites, &info.key));
    api.set_category(info.category.index());
    list.set_settings_key(info.key.clone().into());
    api.set_launch_options(entry.launch_options.clone().into());
    api.set_dosbox_status(
        if games::dosbox_path().is_some() { "DOSBox-X installed" } else { "DOSBox-X not installed" }.into(),
    );
    list.set_settings_open(true);
}

fn persist(c: &Rc<Ctx>) {
    let api = c.app.global::<GameSettingsApi>();
    let i = c.app.global::<GamesApi>().get_settings_index();
    if i < 0 || api.get_pc98() {
        return;
    }
    let Some(info) = card_info(c, i as usize) else { return };
    let key = info.key;
    let mut g = c.games.borrow_mut();
    let runner = g.runner_ids.get(api.get_runner().max(0) as usize).cloned().unwrap_or_else(games::default_runner);
    let entry = g.config.entry(key).or_default();
    entry.launch_options = api.get_launch_options().to_string();
    entry.runner = runner;
    games::save_config(&g.config);
}

pub fn close_settings(c: &Rc<Ctx>) {
    let api = c.app.global::<GamesApi>();
    if !api.get_settings_open() || c.app.global::<GameSettingsApi>().get_picker_open() {
        return;
    }
    persist(c);
    api.set_settings_open(false);
}

fn download_speed_text(bytes_per_sec: u64) -> String {
    if bytes_per_sec >= 1024 * 1024 {
        format!("{:.1} MB/s", bytes_per_sec as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB/s", bytes_per_sec / 1024)
    }
}

fn download_ge(c: &Rc<Ctx>) {
    let api = c.app.global::<GameSettingsApi>();
    api.set_ge_busy(true);
    api.set_ge_status(format!("{}: checking for updates…", games::MANAGED_NAME).into());
    api.set_ge_progress(0.0);
    api.set_ge_progress_text("Checking for updates…".into());
    api.set_ge_progress_failed(false);
    api.set_ge_show_bar(true);
    api.set_ge_pulse(true);
    api.set_ge_progress_visible(true);
    std::thread::spawn(|| {
        let last = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));
        let up_to_date = Arc::new(Mutex::new(false));
        let seen = up_to_date.clone();
        let result = games::install_latest_managed(move |step| {
            if let games::InstallStep::Downloading { percent, .. } = step {
                let mut l = last.lock().unwrap();
                if percent != Some(100) && percent != Some(0) && l.elapsed() < Duration::from_millis(80) {
                    return;
                }
                *l = Instant::now();
            }
            if matches!(step, games::InstallStep::UpToDate) {
                *seen.lock().unwrap() = true;
            }
            post(move |c| {
                let api = c.app.global::<GameSettingsApi>();
                let name = games::MANAGED_NAME;
                match step {
                    games::InstallStep::Checking => {
                        api.set_ge_status(format!("{name}: checking for updates…").into());
                        api.set_ge_progress_text("Checking for updates…".into());
                        api.set_ge_show_bar(true);
                        api.set_ge_pulse(true);
                    }
                    games::InstallStep::UpToDate => {
                        api.set_ge_status(format!("{name}: up to date").into());
                        api.set_ge_progress_text("Up to date".into());
                        api.set_ge_show_bar(false);
                        api.set_ge_pulse(false);
                    }
                    games::InstallStep::Downloading { percent: None, bytes_per_sec } => {
                        api.set_ge_status(format!("{name}: downloading…").into());
                        api.set_ge_progress_text(format!("Downloading…  {}", download_speed_text(bytes_per_sec)).into());
                        api.set_ge_show_bar(true);
                        api.set_ge_pulse(true);
                    }
                    games::InstallStep::Downloading { percent: Some(p), bytes_per_sec } => {
                        api.set_ge_status(format!("{name}: downloading… {p}%").into());
                        api.set_ge_progress(p as f32 / 100.0);
                        let text = if bytes_per_sec > 0 { format!("{p}%  ·  {}", download_speed_text(bytes_per_sec)) } else { format!("{p}%") };
                        api.set_ge_progress_text(text.into());
                        api.set_ge_show_bar(true);
                        api.set_ge_pulse(false);
                    }
                    games::InstallStep::Extracting => {
                        api.set_ge_status(format!("{name}: extracting…").into());
                        api.set_ge_progress_text("Extracting…".into());
                        api.set_ge_show_bar(true);
                        api.set_ge_pulse(true);
                    }
                }
            });
        });
        let up_to_date = *up_to_date.lock().unwrap();
        post(move |c| {
            let api = c.app.global::<GameSettingsApi>();
            api.set_ge_busy(false);
            api.set_ge_pulse(false);
            match result {
                Ok(()) if up_to_date => {}
                Ok(()) => {
                    api.set_ge_progress(1.0);
                    api.set_ge_progress_text("100%".into());
                    api.set_ge_status(ge_status_text().into());
                }
                Err(e) => {
                    api.set_ge_show_bar(true);
                    api.set_ge_progress_text("Failed".into());
                    api.set_ge_progress_failed(true);
                    api.set_ge_status(format!("{}: download failed — {e}", games::MANAGED_NAME).into());
                }
            }
        });
    });
}

fn prompt_for_exe(c: &Rc<Ctx>, i: usize) {
    if c.app.global::<GameSettingsApi>().get_picker_open() {
        return;
    }
    c.app.global::<GameSettingsApi>().set_picker_open(true);
    c.app.global::<GameSettingsApi>().set_picker_error("".into());
    let Some(info) = card_info(c, i) else { return };
    let pc98 = games::is_pc98(&info.key);
    let start_dir = c.games.borrow().picker_start_dir(&info.key).map(Path::to_path_buf);
    let title = if pc98 { format!("Select ROM for {}", info.title) } else { format!("Select EXE for {}", info.title) };
    std::thread::spawn(move || {
        let (patterns, filter): (&[&str], &str) = if pc98 {
            (&["*.hdi", "*.nhd", "*.fdi", "*.img", "*.d88"], "PC-98 ROM images")
        } else {
            (&["*.exe"], "Executable files")
        };
        let picked = filepicker::pick_blocking(&title, patterns, filter, start_dir.as_deref());
        post(move |c| {
            c.app.global::<GameSettingsApi>().set_picker_open(false);
            match picked {
                Picked::File(path) => exe_picked(c, i, path),
                Picked::Cancelled => {}
                Picked::Unavailable => {
                    let message = if cfg!(windows) {
                        "The Windows file dialog could not be opened."
                    } else {
                        "Mukyu Launcher uses your desktop's file chooser. Install xdg-desktop-portal (with a backend for your desktop), or zenity / kdialog, and try again."
                    };
                    if c.app.global::<GamesApi>().get_settings_open() {
                        c.app.global::<GameSettingsApi>().set_picker_error(message.into());
                    } else {
                        c.message("No file chooser available", message);
                    }
                }
            }
        });
    });
}

fn exe_picked(c: &Rc<Ctx>, i: usize, path: PathBuf) {
    let Some(info) = card_info(c, i) else { return };
    let key = info.key;
    {
        let mut g = c.games.borrow_mut();
        let entry = g.config.entry(key.clone()).or_default();
        entry.exe = Some(path.display().to_string());
        if games::is_pc98(&key) {
            entry.runner = "dosbox-x".into();
        }
        games::save_config(&g.config);
        if let Some(dir) = path.parent().filter(|dir| dir.is_dir()) {
            g.last_picker_dir = Some(dir.to_path_buf());
            let _ = crate::util::write_json_atomic(&picker_directory_file(), dir);
        }
    }
    super::update_row(&all_cards(c), i, |r| r.has_exe = true);
    rebuild_cards(c);
    let list = c.app.global::<GamesApi>();
    if list.get_settings_open() && list.get_settings_index() == i as i32 {
        let settings = c.app.global::<GameSettingsApi>();
        settings.set_exe_set(true);
        settings.set_exe_exists(true);
    }
    super::music_ui::config_changed(c);
}

fn open_add_game(c: &Rc<Ctx>) {
    let api = c.app.global::<AddGameApi>();
    api.set_name("".into());
    api.set_category(games::GameCategory::Fangame.index());
    api.set_exe("".into());
    api.set_cover_path("".into());
    api.set_cover_preview(Image::default());
    api.set_error("".into());
    api.set_busy(false);
    api.set_open(true);
}

fn cancel_add_game(c: &Rc<Ctx>) {
    let api = c.app.global::<AddGameApi>();
    if api.get_busy() {
        return;
    }
    api.set_open(false);
}

fn choose_add_exe(c: &Rc<Ctx>) {
    if c.games.borrow().add_picker_open {
        return;
    }
    c.games.borrow_mut().add_picker_open = true;
    c.app.global::<AddGameApi>().set_busy(true);
    let start_dir = c.games.borrow().last_picker_dir.clone();
    std::thread::spawn(move || {
        let picked = filepicker::pick_blocking("Select game executable", &["*.exe"], "Executable files", start_dir.as_deref());
        post(move |c| {
            c.games.borrow_mut().add_picker_open = false;
            let api = c.app.global::<AddGameApi>();
            api.set_busy(false);
            match picked {
                Picked::File(path) => {
                    api.set_exe(path.display().to_string().into());
                    api.set_error("".into());
                }
                Picked::Cancelled => {}
                Picked::Unavailable => api.set_error(picker_unavailable_text().into()),
            }
        });
    });
}

fn choose_add_cover(c: &Rc<Ctx>) {
    if c.games.borrow().add_picker_open {
        return;
    }
    c.games.borrow_mut().add_picker_open = true;
    c.app.global::<AddGameApi>().set_busy(true);
    let start_dir = c.games.borrow().last_picker_dir.clone();
    std::thread::spawn(move || {
        let picked = filepicker::pick_blocking("Select cover image", COVER_FILTER, "Image files", start_dir.as_deref());
        post(move |c| {
            c.games.borrow_mut().add_picker_open = false;
            let api = c.app.global::<AddGameApi>();
            api.set_busy(false);
            match picked {
                Picked::File(path) => match decode_scaled(&path, COVER_PX) {
                    Some(img) => {
                        api.set_cover_path(path.display().to_string().into());
                        api.set_cover_preview(to_pixels(&img).into_image());
                        api.set_error("".into());
                    }
                    None => api.set_error("Could not read that image file. Choose a PNG or JPG image.".into()),
                },
                Picked::Cancelled => {}
                Picked::Unavailable => api.set_error(picker_unavailable_text().into()),
            }
        });
    });
}

fn image_extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"))
        .unwrap_or_else(|| "png".into())
}

fn submit_add_game(c: &Rc<Ctx>) {
    let api = c.app.global::<AddGameApi>();
    if api.get_busy() {
        return;
    }
    let name = api.get_name().trim().to_string();
    let exe = api.get_exe().to_string();
    let cover_path = api.get_cover_path().to_string();
    if name.is_empty() {
        api.set_error("Enter a name for the game.".into());
        return;
    }
    if exe.is_empty() || !Path::new(&exe).is_file() {
        api.set_error("Choose the game's .exe file.".into());
        return;
    }
    if cover_path.is_empty() || !Path::new(&cover_path).is_file() {
        api.set_error("Choose a cover image.".into());
        return;
    }
    if decode_scaled(Path::new(&cover_path), COVER_PX).is_none() {
        api.set_error("Could not read that image file. Choose a PNG or JPG image.".into());
        return;
    }
    let dir = games::custom_covers_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        api.set_error("Could not save the cover image.".into());
        return;
    }
    let id = format!("{:08x}", rand::random::<u32>());
    let file_name = format!("{id}.{}", image_extension(Path::new(&cover_path)));
    let dest = dir.join(&file_name);
    if std::fs::copy(&cover_path, &dest).is_err() {
        api.set_error("Could not save the cover image.".into());
        return;
    }
    let category = games::GameCategory::from_index(api.get_category());
    let key = games::custom_game_key(&id);
    let info = CardInfo {
        key: key.clone(),
        title: name.clone(),
        cover: Some(dest.clone()),
        custom_id: Some(id.clone()),
        category,
    };
    let (index, config) = {
        let mut g = c.games.borrow_mut();
        g.custom.push(CustomGame { id: id.clone(), title: name.clone(), cover: file_name, category });
        games::save_custom_games(&g.custom);
        let entry = g.config.entry(key.clone()).or_default();
        entry.exe = Some(exe.clone());
        entry.runner = games::default_runner();
        entry.launch_options.clear();
        games::save_config(&g.config);
        if let Some(dir) = Path::new(&exe).parent().filter(|d| d.is_dir()) {
            g.last_picker_dir = Some(dir.to_path_buf());
            let _ = crate::util::write_json_atomic(&picker_directory_file(), dir);
        }
        g.infos.push(info.clone());
        (g.infos.len() - 1, g.config.clone())
    };
    let tracker = onecc::OneccSave::load();
    let icon_dir = crate::paths::assets_dir().join("game_icons");
    let row = make_row(&info, &config, &tracker, &icon_dir);
    if let Some(all) = c.games.borrow().all.clone() {
        let _ = all.push_row(row);
    }
    api.set_open(false);
    rebuild_cards(c);
    spawn_cover_loads(c, vec![(index, dest)]);
}

fn change_custom_cover(c: &Rc<Ctx>) {
    let i = c.app.global::<GamesApi>().get_settings_index();
    if i < 0 {
        return;
    }
    let Some(info) = card_info(c, i as usize) else { return };
    let Some(id) = info.custom_id.clone() else { return };
    let settings = c.app.global::<GameSettingsApi>();
    if settings.get_picker_open() || c.games.borrow().add_picker_open {
        return;
    }
    settings.set_picker_open(true);
    c.games.borrow_mut().add_picker_open = true;
    let start_dir = c.games.borrow().last_picker_dir.clone();
    std::thread::spawn(move || {
        let picked = filepicker::pick_blocking("Select cover image", COVER_FILTER, "Image files", start_dir.as_deref());
        post(move |c| {
            c.games.borrow_mut().add_picker_open = false;
            c.app.global::<GameSettingsApi>().set_picker_open(false);
            let i = i as usize;
            match picked {
                Picked::File(path) => {
                    if decode_scaled(&path, COVER_PX).is_none() {
                        c.message("Could not use that image", "The file could not be read as an image. Choose a PNG or JPG image.");
                        return;
                    }
                    let dir = games::custom_covers_dir();
                    if std::fs::create_dir_all(&dir).is_err() {
                        c.message("Could not save the cover image", "The cover image folder could not be created.");
                        return;
                    }
                    let file_name = format!("{id}-{:08x}.{}", rand::random::<u32>(), image_extension(&path));
                    let dest = dir.join(&file_name);
                    if std::fs::copy(&path, &dest).is_err() {
                        c.message("Could not save the cover image", "The cover image could not be copied.");
                        return;
                    }
                    let old = {
                        let mut g = c.games.borrow_mut();
                        let Some(entry) = g.custom.iter_mut().find(|g| g.id == id) else {
                            let _ = std::fs::remove_file(&dest);
                            return;
                        };
                        let old = entry.cover.clone();
                        entry.cover = file_name;
                        games::save_custom_games(&g.custom);
                        if let Some(info) = g.infos.get_mut(i) {
                            info.cover = Some(dest.clone());
                        }
                        old
                    };
                    if !old.is_empty() {
                        let _ = std::fs::remove_file(games::custom_cover_path(&old));
                    }
                    let icon = decode_scaled(&dest, 96)
                        .map(|ic| to_pixels(&ic).into_image())
                        .unwrap_or_default();
                    if let Some(all) = c.games.borrow().all.clone() {
                        super::update_row(&all, i, |row| {
                            row.cover = Image::default();
                            row.grid_cover = Image::default();
                            row.gray = Image::default();
                            row.loaded = false;
                            row.icon = icon;
                        });
                        publish_card(c, i);
                    }
                    spawn_cover_loads(c, vec![(i, dest)]);
                }
                Picked::Cancelled => {}
                Picked::Unavailable => c.message("No file chooser available", picker_unavailable_text()),
            }
        });
    });
}

fn remove_custom_game(c: &Rc<Ctx>) {
    let i = c.app.global::<GamesApi>().get_settings_index();
    if i < 0 {
        return;
    }
    let Some(info) = card_info(c, i as usize) else { return };
    let Some(id) = info.custom_id.clone() else { return };
    let title = info.title.clone();
    let c2 = c.clone();
    c.dialog(
        "Remove custom game",
        &format!("Remove \"{title}\" from the library? This does not delete the game files."),
        &[("Remove", ACCENT), ("Cancel", NEUTRAL)],
        1,
        Some(Box::new(move |choice| {
            if choice == 0 {
                remove_custom_game_now(&c2, &id);
            }
        })),
    );
}

fn remove_custom_game_now(c: &Rc<Ctx>, id: &str) {
    let key = games::custom_game_key(id);
    let Some(i) = c.games.borrow().infos.iter().position(|info| info.key == key) else { return };
    let cover = {
        let mut g = c.games.borrow_mut();
        g.infos.remove(i);
        let cover = match g.custom.iter().position(|g| g.id == id) {
            Some(pos) => g.custom.remove(pos).cover,
            None => String::new(),
        };
        games::save_custom_games(&g.custom);
        g.config.remove(&key);
        games::save_config(&g.config);
        cover
    };
    if !cover.is_empty() {
        let _ = std::fs::remove_file(games::custom_cover_path(&cover));
    }
    {
        let mut theme = c.theme.borrow_mut();
        let before = theme.hidden_games.len() + theme.favorites.len() + theme.last_played.len();
        theme.hidden_games.retain(|k| k != &key);
        theme.favorites.retain(|k| k != &key);
        theme.last_played.remove(&key);
        if theme.hidden_games.len() + theme.favorites.len() + theme.last_played.len() != before {
            theme.save();
        }
    }
    {
        let list = c.app.global::<GamesApi>();
        list.set_settings_index(-1);
        list.set_settings_open(false);
    }
    if let Some(all) = c.games.borrow().all.clone() {
        let _ = all.remove_row(i);
    }
    rebuild_cards(c);
    super::music_ui::config_changed(c);
}

/// (infos index, key, title) for each shown non-hidden game.
fn random_pool(c: &Ctx) -> Vec<(usize, String, String)> {
    // Hidden games stay out of the pool even while "show hidden games" is on.
    let hidden = c.theme.borrow().hidden_games.clone();
    let state = c.games.borrow();
    let mut pool = Vec::new();
    for &i in &state.visible {
        let Some(info) = state.infos.get(i) else { continue };
        if is_hidden(&hidden, &info.key) {
            continue;
        }
        pool.push((i, info.key.clone(), info.title.clone()));
    }
    pool
}

/// Random shot type for a game, avoiding `avoid` when there is another shot
/// to pick.
fn pick_shot(key: &str, avoid: Option<&str>) -> Option<String> {
    use rand::seq::SliceRandom;
    let shots = onecc::shot_types(key)?;
    let mut choices: Vec<&str> = shots.iter().copied().filter(|s| Some(*s) != avoid).collect();
    if choices.is_empty() {
        choices = shots.to_vec();
    }
    choices.choose(&mut rand::thread_rng()).map(|s| s.to_string())
}

/// Picks a random shown game and shows the result with Launch / Roll again /
/// Close buttons. Launch asks for a game file when the game has none set.
fn open_random_game(c: &Rc<Ctx>) {
    use rand::seq::SliceRandom;
    let pool = random_pool(c);
    if pool.is_empty() {
        let message = if c.games.borrow().infos.is_empty() {
            "There are no games to pick from."
        } else {
            "No non-hidden game is shown. Clear the search or unhide a game."
        };
        c.message("Random game", message);
        return;
    }
    let last = c.games.borrow().last_random.clone();
    let mut candidates: Vec<&(usize, String, String)> = pool.iter().collect();
    if candidates.len() > 1 {
        candidates.retain(|(_, key, _)| last.as_deref() != Some(key.as_str()));
    }
    let Some((index, key, title)) = candidates.choose(&mut rand::thread_rng()).map(|p| (*p).clone()) else { return };
    c.games.borrow_mut().last_random = Some(key.clone());
    c.dialog(
        "Random game",
        &title,
        &[("Launch", ACCENT), ("Roll again", NEUTRAL), ("Close", NEUTRAL)],
        2,
        Some(Box::new(move |choice| {
            let c = ctx();
            match choice {
                0 => {
                    let has_exe = c.games.borrow().config.get(&key).map_or(false, GameEntry::exe_exists);
                    if has_exe {
                        launch(&c, index);
                    } else {
                        prompt_for_exe(&c, index);
                    }
                }
                1 => open_random_game(&c),
                _ => {}
            }
        })),
    );
}

/// Rolls a random shot type for one game and shows the result with Launch /
/// Roll again / Close buttons. Roll again keeps the same game.
fn open_random_shot(c: &Rc<Ctx>, index: usize, avoid: Option<String>) {
    let Some(info) = card_info(c, index) else { return };
    let Some(shot) = pick_shot(&info.key, avoid.as_deref()) else {
        c.message("Random shot type", &format!("{} has no shot types in the launcher.", info.title));
        return;
    };
    let message = format!("{}\n\nShot type: {shot}", info.title);
    c.dialog(
        "Random shot type",
        &message,
        &[("Launch", ACCENT), ("Roll again", NEUTRAL), ("Close", NEUTRAL)],
        2,
        Some(Box::new(move |choice| {
            let c = ctx();
            match choice {
                0 => {
                    close_settings(&c);
                    let has_exe = c.games.borrow().config.get(&info.key).map_or(false, GameEntry::exe_exists);
                    if has_exe {
                        launch(&c, index);
                    } else {
                        prompt_for_exe(&c, index);
                    }
                }
                1 => open_random_shot(&c, index, Some(shot.clone())),
                _ => {}
            }
        })),
    );
}

fn random_shot_for_settings(c: &Rc<Ctx>) {
    let i = c.app.global::<GamesApi>().get_settings_index();
    if i < 0 {
        return;
    }
    open_random_shot(c, i as usize, None);
}

fn open_game_folder(c: &Rc<Ctx>) {
    let i = c.app.global::<GamesApi>().get_settings_index();
    if i < 0 {
        return;
    }
    let Some(info) = card_info(c, i as usize) else { return };
    let exe = c.games.borrow().config.get(&info.key).and_then(|e| e.exe.clone());
    let dir = exe
        .as_deref()
        .and_then(|e| Path::new(e).parent())
        .filter(|d| d.is_dir())
        .map(Path::to_path_buf);
    let Some(dir) = dir else {
        c.message("Game folder not found", "The game file does not exist anymore. Choose the game file again.");
        return;
    };
    if let Err(e) = open::that_detached(&dir) {
        c.message("Could not open the game folder", &format!("{}: {e}", dir.display()));
    }
}

fn running_alive(c: &Rc<Ctx>) -> bool {
    c.games.borrow_mut().running.as_mut().map_or(false, |r| r.proc.alive())
}

#[derive(Clone)]
struct ThpracGame {
    exe: PathBuf,
    key: String,
    title: String,
}

/// Show a thprac error inside the Mukyu Launcher window.
fn thprac_failure_ui(c: &Rc<Ctx>, message: &str, info: ThpracGame) {
    super::focus_window(c);
    c.dialog(
        "thprac auto-inject failed",
        message,
        &[("Choose thprac…", ACCENT), ("OK", NEUTRAL)],
        1,
        Some(Box::new(move |choice| {
            if choice == 0 {
                choose_thprac_for_retry(&ctx(), info);
            }
        })),
    );
}

/// Show a thprac error. The General setting picks the dialog inside the
/// Mukyu Launcher window or the native dialog that stays over fullscreen games.
fn report_thprac_failure(message: String, info: ThpracGame) {
    post(move |c| {
        if c.theme.borrow().thprac_error_in_launcher {
            thprac_failure_ui(c, &message, info);
        } else {
            report_thprac_failure_over_game(message, info);
        }
    });
}

/// Show the thprac error on a worker thread as a native task dialog, so the
/// error and the retry action stay visible over fullscreen games. On other
/// platforms the Slint dialog is used.
fn report_thprac_failure_over_game(message: String, info: ThpracGame) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        let choice = crate::platform::task_dialog(
            "Mukyu Launcher",
            "thprac auto-inject failed",
            &message,
            &[("Choose thprac…", 100), ("OK", 1)],
            1,
        );
        if choice == Some(100) {
            post(move |c| choose_thprac_for_retry(&c, info));
        }
    });
    #[cfg(not(windows))]
    thprac_failure_ui(&ctx(), &message, info);
}

fn choose_thprac_for_retry(c: &Rc<Ctx>, info: ThpracGame) {
    let close_after = c.theme.borrow().close_after_thprac;
    super::choose_thprac_async(move |_, thprac| {
        let retry_info = info.clone();
        crate::thprac::retry_inject_async(
            thprac,
            info.exe,
            info.key,
            info.title,
            move |result| match result {
                Ok(message) if crate::thprac::inject_succeeded(&message) => {
                    if close_after {
                        post(|c| super::quit(c));
                    } else {
                        show_thprac_attached(message);
                    }
                }
                Err(message) => report_thprac_failure(message, retry_info),
                Ok(message) => report_thprac_failure(message, retry_info),
            },
        );
    });
}

fn show_thprac_attached(message: String) {
    #[cfg(windows)]
    {
        let _ = crate::platform::task_dialog("Mukyu Launcher", "thprac attached", &message, &[("OK", 1)], 1);
    }
    #[cfg(not(windows))]
    {
        post(move |c| {
            super::focus_window(&c);
            c.message("thprac attached", &message);
        });
    }
}

fn launch(c: &Rc<Ctx>, i: usize) {
    let Some(info) = card_info(c, i) else { return };
    let entry = c.games.borrow().config.get(&info.key).cloned().unwrap_or_default();
    let Some(exe) = entry.exe.clone() else { return };
    let runner = if games::is_pc98(&info.key) {
        "dosbox-x".to_string()
    } else if cfg!(windows) {
        "wine".to_string()
    } else {
        games::effective_runner(&entry.runner)
    };

    if running_alive(c) {
        let (current_title, same) = {
            let g = c.games.borrow();
            let r = g.running.as_ref().unwrap();
            (r.title.clone(), r.key == info.key)
        };
        let (heading, message, confirm) = if same {
            ("This game is already running".to_string(), format!("{} is already running.", info.title), "Close & Relaunch")
        } else {
            ("A game is already running".to_string(), format!("Close {current_title} first and then launch {}?", info.title), "Close Current Game")
        };
        c.dialog(
            &heading,
            &message,
            &[(confirm, ACCENT), ("Cancel", NEUTRAL)],
            1,
            Some(Box::new(move |choice| {
                if choice == 0 {
                    stop_then(&ctx(), Box::new(move || launch(&ctx(), i)));
                }
            })),
        );
        return;
    }
    let proton_missing = |c: &Rc<Ctx>| {
        c.dialog(
            &format!("{} is not installed", games::MANAGED_NAME),
            &format!("Download {0} from the settings for {1} before launching this game with {0}.", games::MANAGED_NAME, info.title),
            &[("OK", ACCENT)],
            0,
            None,
        )
    };
    let dosbox_missing = |c: &Rc<Ctx>| {
        c.dialog(
            "DOSBox-X is not installed",
            "Use the Download DOSBox-X button in the settings, or manually install DOSBox-X and restart the app.",
            &[("OK", ACCENT)],
            0,
            None,
        )
    };
    let steam_app = if games::is_pc98(&info.key) { None } else { games::steam_app_id(Path::new(&exe)) };
    if steam_app.is_none() && runner == games::MANAGED_RUNNER && !games::managed_installed() {
        return proton_missing(c);
    }
    let plan = if let Some(app_id) = steam_app {
        games::LaunchPlan { command: games::steam_launch_command(app_id), env: vec![] }
    } else {
        match games::build_launch_command(&exe, &entry.launch_options, &runner, &info.key) {
        Ok(p) => p,
        Err(LaunchError::DosboxMissing) => return dosbox_missing(c),
        Err(LaunchError::ProtonMissing) => return proton_missing(c),
        Err(LaunchError::BadPath) => {
            return c.message("Unsupported file name", "Rename the disk image so its path contains no double quotes (\"), then select it again.")
        }
        }
    };
    if plan.command.is_empty() {
        return;
    }
    let session = format!("{:016x}", rand::random::<u64>());
    let game_dir = Path::new(&exe).parent().map(Path::to_path_buf).unwrap_or_default();
    let proton = steam_app.is_none() && games::is_proton_runner(&runner);
    let mut cmd = Command::new(&plan.command[0]);
    cmd.args(&plan.command[1..]);
    cmd.env_clear().envs(platform::host_env()).envs(plan.env.iter().cloned());
    cmd.env(platform::SESSION_ENV_VAR, &session);
    if game_dir.is_dir() {
        cmd.current_dir(&game_dir);
    }
    cmd.stdin(Stdio::null());
    if proton {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else if cfg!(windows) {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    } else if let Some(log) = games::open_launch_log(&plan.command, &runner, &info.key) {
        match log.try_clone() {
            Ok(err) => {
                cmd.stdout(log).stderr(err);
            }
            Err(_) => {
                cmd.stdout(log);
            }
        }
    }
    if steam_app.is_some() {
        platform::no_window(&mut cmd);
    }
    platform::detach(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let mut detail = e.to_string();
            if e.raw_os_error() == Some(740) {
                detail = "This game needs administrator rights. Start the launcher as administrator, or turn off \"Run this program as an administrator\" in the game's .exe Properties > Compatibility.".into();
            }
            if !cfg!(windows) {
                if let Some(mut log) = games::open_launch_log(&plan.command, &runner, &info.key) {
                    use std::io::Write;
                    let _ = writeln!(log, "Could not start: {e}");
                }
            }
            c.dialog(&format!("Could not start {}", info.title), &detail, &[("OK", ACCENT)], 0, None);
            return;
        }
    };
    {
        let mut theme = c.theme.borrow_mut();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        theme.last_played.insert(info.key.clone(), now);
        theme.save();
    }
    rebuild_cards(c);
    let lines = Arc::new(Mutex::new(Vec::new()));
    if proton {
        let mut log = games::open_launch_log(&plan.command, &runner, &info.key);
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        for stream in [out.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>), err.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)]
            .into_iter()
            .flatten()
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let lines = lines.clone();
        std::thread::spawn(move || {
            let ansi = regex::Regex::new(r"\x1b\[[0-9;]*m").unwrap();
            for raw in rx {
                if let Some(log) = log.as_mut() {
                    use std::io::Write;
                    let _ = writeln!(log, "{raw}");
                }
                let clean = ansi.replace_all(&raw, "").trim().to_string();
                if !clean.is_empty() {
                    let mut l = lines.lock().unwrap();
                    l.push(clean);
                    let n = l.len();
                    if n > 6 {
                        l.drain(..n - 6);
                    }
                }
            }
        });
    }
    // Auto-inject thprac into the game process we just started.
    let close_after = c.theme.borrow().close_after_thprac;
    let auto_inject = c.theme.borrow().auto_inject_thprac;
    let thprac_game = ThpracGame {
        exe: PathBuf::from(&exe),
        key: info.key.to_string(),
        title: info.title.to_string(),
    };
    if close_after {
        // Watch every launch path for a manual thprac attach, including Steam
        // games, auto-inject failures, and auto-inject turned off.
        crate::thprac::watch_attach_async(
            child.id(),
            thprac_game.exe.clone(),
            thprac_game.key.clone(),
            || post(|c| super::quit(c)),
        );
    }
    if steam_app.is_none() && auto_inject {
        match crate::thprac::configured() {
            Some(thprac) => {
                let pid = child.id();
                let info_cb = thprac_game.clone();
                crate::thprac::inject_async(
                    thprac,
                    pid,
                    thprac_game.exe.clone(),
                    thprac_game.key.clone(),
                    thprac_game.title.clone(),
                    move |result| match result {
                        Ok(message) => {
                            if close_after && crate::thprac::inject_succeeded(&message) {
                                post(|c| super::quit(c));
                            }
                        }
                        Err(e) => report_thprac_failure(e, info_cb),
                    },
                );
            }
            None => {
                let saved = crate::thprac::saved_path();
                if !saved.trim().is_empty() {
                    let message = format!("No thprac executable was found at \"{saved}\". Choose the thprac executable again in Settings.");
                    report_thprac_failure(message, thprac_game.clone());
                }
            }
        }
    }
    let running = Running {
        proc: match steam_app {
            Some(app_id) => GameProcess::new(child, session)
                .watching(Path::new(&exe).parent().map(Path::to_path_buf).unwrap_or_default(), app_id),
            None => GameProcess::new(child, session),
        },
        key: info.key.clone(),
        title: info.title.clone(),
        proton,
        lines,
        reported: false,
    };
    c.games.borrow_mut().running = Some(running);
    let api = c.app.global::<GamesApi>();
    api.set_running_key(info.key.clone().into());
    api.set_running_title(info.title.clone().into());
    api.set_running_visible(true);

    let poll = slint::Timer::default();
    poll.start(slint::TimerMode::Repeated, Duration::from_millis(250), || poll_running(&ctx()));
    c.games.borrow_mut().timers = vec![poll];
}

fn check_proton_error(c: &Rc<Ctx>) {
    let report = {
        let mut g = c.games.borrow_mut();
        let Some(r) = g.running.as_mut() else { return };
        match (r.proton, r.proc.exit_status, r.proc.stopping, r.reported) {
            (true, Some(code), false, false) if code != 0 => {
                r.reported = true;
                Some((code, r.lines.lock().unwrap().join("\n")))
            }
            _ => None,
        }
    };
    if let Some((code, details)) = report {
        let details: String = details.chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
        c.dialog(
            "GE-Proton error",
            &format!("GE-Proton exited with code {code}.\n\n{details}\n\nFull log: {}", games::launch_log_path().display()),
            &[("OK", ACCENT)],
            0,
            None,
        );
    }
}

fn poll_running(c: &Rc<Ctx>) {
    let alive = running_alive(c);
    check_proton_error(c);
    if !alive {
        finish_running(c);
    }
}

fn finish_running(c: &Rc<Ctx>) {
    let (finished, timers) = {
        let mut g = c.games.borrow_mut();
        (g.running.take(), std::mem::take(&mut g.timers))
    };
    super::after(0, move || drop(timers));
    drop(finished);
    let api = c.app.global::<GamesApi>();
    api.set_running_visible(false);
    super::after(400, || {
        let c = ctx();
        if c.games.borrow().running.is_none() {
            c.app.global::<GamesApi>().set_running_key("".into());
        }
    });
}

fn stop_game(c: &Rc<Ctx>) {
    {
        let mut g = c.games.borrow_mut();
        let Some(r) = g.running.as_mut() else { return };
        r.proc.snapshot_tree();
        r.proc.signal(false);
    }
    let started = Instant::now();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let c = ctx();
        if c.games.borrow().running.is_none() {
            return;
        }
        if !running_alive(&c) {
            finish_running(&c);
        } else if started.elapsed() >= Duration::from_millis(1000) {
            if let Some(r) = c.games.borrow_mut().running.as_mut() {
                r.proc.signal(true);
            }
            finish_running(&c);
        }
    });
    c.games.borrow_mut().timers.push(t);
}

fn stop_then(c: &Rc<Ctx>, then: Box<dyn FnOnce()>) {
    if c.games.borrow().running.is_none() {
        return then();
    }
    if let Some(r) = c.games.borrow_mut().running.as_mut() {
        r.proc.signal(false);
    }
    let started = Instant::now();
    let then = std::cell::RefCell::new(Some(then));
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let c = ctx();
        let done = !running_alive(&c) || started.elapsed() >= Duration::from_millis(1500);
        if !done {
            return;
        }
        if running_alive(&c) {
            if let Some(r) = c.games.borrow_mut().running.as_mut() {
                r.proc.signal(true);
            }
        }
        finish_running(&c);
        if let Some(f) = then.borrow_mut().take() {
            super::after(0, f);
        }
    });
    c.games.borrow_mut().timers.push(t);
}

#[allow(dead_code)]
fn card_index(c: &Ctx, key: &str) -> Option<usize> {
    index_of(c, key)
}

#[allow(dead_code)]
fn cards_len(c: &Ctx) -> usize {
    cards(c).row_count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_shot_comes_from_the_game_table() {
        let table = onecc::table("th10").unwrap();
        for _ in 0..20 {
            let shot = pick_shot("th10", None).unwrap();
            assert!(table.shots.contains(&shot.as_str()));
        }
        let other = pick_shot("th10", Some("Reimu A")).unwrap();
        assert_ne!(other, "Reimu A");
        assert_eq!(pick_shot("custom-abc123", None), None);
    }

    #[test]
    fn random_shot_supports_pc98_and_new_classic() {
        for key in ["th1", "th2", "th3", "th4", "th5", "th6nc"] {
            let shots = onecc::shot_types(key).unwrap();
            let shot = pick_shot(key, None).unwrap();
            assert!(shots.contains(&shot.as_str()), "{key} returned {shot}");
        }
        assert_eq!(onecc::shot_types("th6nc"), onecc::shot_types("th6"));
    }

    #[test]
    fn unassigned_game_uses_the_last_picker_directory() {
        let dir = std::env::current_dir().unwrap();
        let state = GamesState {
            last_picker_dir: Some(dir.clone()),
            ..Default::default()
        };

        assert_eq!(state.picker_start_dir("th06"), Some(dir.as_path()));
    }
}
