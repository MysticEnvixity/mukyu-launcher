use std::collections::BTreeSet;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{ctx, post, Ctx};
use crate::filepicker::{self, Picked};
use crate::onecc::{self, OneccSave};
use crate::theme::ThemeSettings;
use crate::{
    ExportApi, ExportGame, OneccApi, OneccCell, OneccGame, OneccPinned, OneccRow, OneccSuggestion, StatGame, StatTerm,
    StatsApi,
};

#[derive(Clone)]
struct ExportRow {
    key: String,
    title: String,
    cleared: i32,
    total: i32,
    selected: bool,
}

/// Keeps the nested models around so a single edit only touches one cell.
#[derive(Default)]
pub struct OneccState {
    save: OneccSave,
    /// [game][shot] -> cell model, indexed like `onecc::TABLES`.
    cells: Vec<Vec<Rc<VecModel<OneccCell>>>>,
    /// Exposed (filtered) card index -> index into `onecc::TABLES`.
    visible: Vec<usize>,
    filter: i32,
    search: String,
    /// The filtered list bound to the UI; rows share the cell models in `cells`.
    games: Rc<VecModel<OneccGame>>,
    /// Games hidden in the library settings stay out of the tracker too.
    hidden: BTreeSet<String>,
    /// Selected difficulty chip in the next-clear panel ("All" by default).
    suggestion_filter: String,
    export_games: Vec<ExportRow>,
}

impl OneccState {
    fn load() -> Self {
        let save = OneccSave::load();
        let hidden: BTreeSet<String> = ThemeSettings::load().hidden_games.into_iter().collect();
        let mut cells_all = Vec::with_capacity(onecc::TABLES.len());
        for table in onecc::TABLES {
            let mut row_cells = Vec::with_capacity(table.shots.len());
            for shot in table.shots {
                let mut cells = Vec::with_capacity(table.difficulties.len());
                for difficulty in table.difficulties {
                    let label = save.get(table.key, shot, difficulty);
                    cells.push(OneccCell { text: label.into(), tone: onecc::tone(label) });
                }
                row_cells.push(Rc::new(VecModel::from(cells)));
            }
            cells_all.push(row_cells);
        }
        Self {
            save,
            cells: cells_all,
            visible: Vec::new(),
            filter: 0,
            search: String::new(),
            games: Rc::new(VecModel::from(Vec::<OneccGame>::new())),
            hidden,
            suggestion_filter: "All".into(),
            export_games: Vec::new(),
        }
    }

    fn valid_filter(label: &str) -> bool {
        matches!(label, "All" | "Easy" | "Normal" | "Hard" | "Lunatic" | "Extra" | "Phantasm")
    }

    fn filter_arg(&self) -> Option<&str> {
        if self.suggestion_filter == "All" {
            None
        } else {
            Some(self.suggestion_filter.as_str())
        }
    }

    fn total_of(table: &onecc::GameTable) -> i32 {
        onecc::cell_count(table) as i32
    }

    fn matches(&self, game: usize) -> bool {
        let Some(table) = onecc::TABLES.get(game) else { return false };
        if self.hidden.contains(table.key) {
            return false;
        }
        let total = Self::total_of(table) as usize;
        let cleared = self.save.cleared_count(table.key);
        let pass = match self.filter {
            1 => cleared > 0 && cleared < total,
            2 => total > 0 && cleared == total,
            3 => cleared == 0,
            _ => true,
        };
        if !pass {
            return false;
        }
        let query = self.search.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        if onecc::title(table.key).to_lowercase().contains(&query) {
            return true;
        }
        if table.shots.iter().any(|shot| shot.to_lowercase().contains(&query)) {
            return true;
        }
        self.save.games.get(table.key).map_or(false, |shots| {
            shots.values().flat_map(|diffs| diffs.values()).any(|label| label.to_lowercase().contains(&query))
        })
    }

    /// Rebuilds the exposed game list from the current filter and search text.
    fn rebuild(&mut self) -> ModelRc<OneccGame> {
        let mut exposed = Vec::new();
        let mut visible = Vec::new();
        for (i, table) in onecc::TABLES.iter().enumerate() {
            if !self.matches(i) {
                continue;
            }
            let mut rows = Vec::with_capacity(table.shots.len());
            for (r, shot) in table.shots.iter().enumerate() {
                let cells = &self.cells[i][r];
                rows.push(OneccRow { name: (*shot).into(), cells: ModelRc::new(cells.clone()) });
            }
            let columns = table.difficulties.iter().map(|d| (*d).into()).collect::<Vec<_>>();
            exposed.push(OneccGame {
                key: table.key.into(),
                title: onecc::title(table.key).into(),
                row_label: table.row_label.into(),
                columns: ModelRc::new(VecModel::from(columns)),
                rows: ModelRc::new(VecModel::from(rows)),
                cleared: self.save.cleared_count(table.key) as i32,
                total: Self::total_of(table),
                extra_span: onecc::extra_span(table) as i32,
                collapsed: self.save.collapsed.contains(table.key),
            });
            visible.push(i);
        }
        self.visible = visible;
        self.games = Rc::new(VecModel::from(exposed));
        ModelRc::new(self.games.clone())
    }

    fn real(&self, exposed: i32) -> Option<usize> {
        usize::try_from(exposed).ok().and_then(|i| self.visible.get(i).copied())
    }

    /// (cleared cells, total cells, fully cleared games) across shown games.
    fn totals(&self) -> (i32, i32, i32) {
        let mut cleared = 0;
        let mut total = 0;
        let mut complete = 0;
        for table in onecc::TABLES.iter().filter(|t| !self.hidden.contains(t.key)) {
            let t = Self::total_of(table);
            let c = self.save.cleared_count(table.key) as i32;
            cleared += c;
            total += t;
            if t > 0 && c == t {
                complete += 1;
            }
        }
        (cleared, total, complete)
    }

    fn update_exposed_count(&mut self, exposed: i32, key: &str) {
        let Some(mut row) = self.games.row_data(exposed as usize) else { return };
        let cleared = self.save.cleared_count(key) as i32;
        if row.cleared != cleared {
            row.cleared = cleared;
            self.games.set_row_data(exposed as usize, row);
        }
    }

    fn set_text(&mut self, exposed: i32, row: i32, col: i32, text: &str) {
        let Some(game) = self.real(exposed) else { return };
        let (Some(table), Some(row_cells)) = (onecc::TABLES.get(game), self.cells.get(game)) else { return };
        let (Some(shot), Some(difficulty)) =
            (table.shots.get(row as usize), table.difficulties.get(col as usize))
        else {
            return;
        };
        let Some(cells) = row_cells.get(row as usize).cloned() else { return };

        self.save.set(table.key, shot, difficulty, text);
        let label = self.save.get(table.key, shot, difficulty).to_string();
        if !label.trim().is_empty() {
            self.save.dismissed.retain(|cell| !cell.matches(table.key, shot, difficulty));
        }
        cells.set_row_data(col as usize, OneccCell { text: label.clone().into(), tone: onecc::tone(&label) });
        self.update_exposed_count(exposed, table.key);
    }

    fn toggle_game(&mut self, exposed: i32) -> bool {
        let Some(game) = self.real(exposed) else { return false };
        let Some(table) = onecc::TABLES.get(game) else { return false };
        let collapsed = if self.save.collapsed.remove(table.key) {
            false
        } else {
            self.save.collapsed.insert(table.key.to_string());
            true
        };
        if let Some(mut row) = self.games.row_data(exposed as usize) {
            row.collapsed = collapsed;
            self.games.set_row_data(exposed as usize, row);
        }
        true
    }

    fn set_all_collapsed(&mut self, collapsed: bool) {
        for table in onecc::TABLES {
            if collapsed {
                self.save.collapsed.insert(table.key.to_string());
            } else {
                self.save.collapsed.remove(table.key);
            }
        }
    }
}

fn first_expanded(state: &OneccState) -> Option<(i32, i32, i32)> {
    for (exposed, &real) in state.visible.iter().enumerate() {
        let Some(table) = onecc::TABLES.get(real) else { continue };
        if !state.save.collapsed.contains(table.key) && !table.shots.is_empty() && !table.difficulties.is_empty() {
            return Some((exposed as i32, 0, 0));
        }
    }
    None
}

fn current_selection(api: &OneccApi) -> Option<(i32, i32, i32)> {
    let (game, row, col) = (api.get_selected_game(), api.get_selected_row(), api.get_selected_col());
    if game >= 0 && row >= 0 && col >= 0 { Some((game, row, col)) } else { None }
}

fn set_selection(api: &OneccApi, selection: Option<(i32, i32, i32)>) {
    let (game, row, col) = selection.unwrap_or((-1, -1, -1));
    api.set_selected_game(game);
    api.set_selected_row(row);
    api.set_selected_col(col);
}

fn selection_is_expanded(state: &OneccState, selection: Option<(i32, i32, i32)>) -> bool {
    let Some((game, _, _)) = selection else { return false };
    let Some(&real) = state.visible.get(game as usize) else { return false };
    let Some(table) = onecc::TABLES.get(real) else { return false };
    !state.save.collapsed.contains(table.key)
}

fn move_selection(state: &OneccState, api: &OneccApi, dx: i32, dy: i32) {
    let Some((game, row, col)) = current_selection(api) else {
        set_selection(api, first_expanded(state));
        return;
    };
    let Some(&real) = state.visible.get(game as usize) else {
        set_selection(api, first_expanded(state));
        return;
    };
    let Some(table) = onecc::TABLES.get(real) else { return };
    if state.save.collapsed.contains(table.key) {
        set_selection(api, first_expanded(state));
        return;
    }
    let rows = table.shots.len() as i32;
    let cols = table.difficulties.len() as i32;
    if rows == 0 || cols == 0 {
        set_selection(api, first_expanded(state));
        return;
    }
    let mut next_game = game;
    let mut next_row = row.clamp(0, rows - 1);
    let mut next_col = col.clamp(0, cols - 1);
    if dx != 0 {
        next_col = (next_col + dx).clamp(0, cols - 1);
    } else if dy != 0 {
        let target = next_row + dy;
        if target >= 0 && target < rows {
            next_row = target;
        } else {
            let step = if dy < 0 { -1 } else { 1 };
            let mut index = game + step;
            while index >= 0 && (index as usize) < state.visible.len() {
                let other = state.visible[index as usize];
                let Some(other_table) = onecc::TABLES.get(other) else { index += step; continue };
                if !state.save.collapsed.contains(other_table.key)
                    && !other_table.shots.is_empty()
                    && !other_table.difficulties.is_empty()
                {
                    next_game = index;
                    next_row = if dy < 0 { other_table.shots.len() as i32 - 1 } else { 0 };
                    next_col = next_col.clamp(0, other_table.difficulties.len() as i32 - 1);
                    break;
                }
                index += step;
            }
        }
    }
    let span = onecc::extra_span(table) as i32;
    if next_game == game && span > 1 && next_col == cols - 1 {
        let base = (row.clamp(0, rows - 1) / span) * span;
        if dx != 0 {
            next_row = (next_row / span) * span;
        } else if dy != 0 {
            let stepped = base + dy * span;
            next_row = if stepped >= 0 && stepped < rows { stepped } else { base };
        }
    }
    set_selection(api, Some((next_game, next_row, next_col)));
}

fn push_suggestions(api: &OneccApi, state: &OneccState) {
    let items: Vec<OneccSuggestion> = onecc::next_clears_filtered(
        &state.save,
        &state.hidden,
        3,
        state.filter_arg(),
        &state.save.dismissed,
    )
    .into_iter()
    .map(|s| OneccSuggestion {
        key: s.key.into(),
        title: onecc::title(s.key).into(),
        shot: s.shot.into(),
        difficulty: s.difficulty.into(),
        pinned: state
            .save
            .pinned
            .as_ref()
            .is_some_and(|p| p.matches(s.key, s.shot, s.difficulty)),
    })
    .collect();
    api.set_suggestions(super::model(items));
    let pinned: Vec<OneccPinned> = state
        .save
        .pinned
        .iter()
        .filter_map(|p| {
            let table = onecc::table(&p.key)?;
            if !table.shots.contains(&p.shot.as_str()) || !table.difficulties.contains(&p.difficulty.as_str()) {
                return None;
            }
            Some(OneccPinned {
                key: p.key.clone().into(),
                title: onecc::title(&p.key).into(),
                shot: p.shot.clone().into(),
                difficulty: p.difficulty.clone().into(),
                done: onecc::is_clear(state.save.get(&p.key, &p.shot, &p.difficulty)),
            })
        })
        .collect();
    api.set_pinned_goal(super::model(pinned));
    api.set_hidden_suggestions(state.save.dismissed.len() as i32);
    api.set_suggestion_filter(state.suggestion_filter.clone().into());
}

fn push_export(api: &ExportApi, state: &OneccState) {
    let items: Vec<ExportGame> = state
        .export_games
        .iter()
        .map(|g| ExportGame {
            key: g.key.clone().into(),
            title: g.title.clone().into(),
            cleared: g.cleared,
            total: g.total,
            selected: g.selected,
        })
        .collect();
    api.set_games(super::model(items));
    api.set_selected_count(state.export_games.iter().filter(|g| g.selected).count() as i32);
}

struct FoundScores {
    files: Vec<(String, std::path::PathBuf)>,
}

fn is_real_score_file(path: &std::path::Path) -> bool {
    let Ok(data) = std::fs::read(path) else { return false };
    data.len() >= 64 && data.iter().take(512).filter(|&&b| b != 0).count() >= 8
}

fn find_score_files() -> FoundScores {
    let config = crate::games::load_config();
    let shanghai = dirs::config_dir().map(|d| d.join("ShanghaiAlice"));
    let mut files = Vec::new();
    for table in onecc::TABLES {
        let Some(name) = crate::scorefile::default_score_file(table.key) else { continue };
        let mut found: Option<std::path::PathBuf> = None;
        if let (Some(base), Some(dir_name)) = (&shanghai, crate::scorefile::shanghai_alice_dir(table.key)) {
            let dir = base.join(dir_name);
            if dir.is_dir() {
                let mut names = Vec::new();
                if let Some(sname) = crate::scorefile::shanghai_alice_score_file(table.key) {
                    names.push(sname);
                }
                if table.key == "th6" {
                    names.push("score.dat");
                }
                for candidate in names {
                    let path = dir.join(candidate);
                    if is_real_score_file(&path) {
                        found = Some(path);
                        break;
                    }
                }
            }
        }
        if found.is_none() {
            if let Some(entry) = config.get(table.key) {
                if let Some(exe) = entry.exe.as_deref().filter(|e| !e.is_empty()) {
                    if let Some(dir) = std::path::Path::new(exe).parent() {
                        let path = dir.join(name);
                        if is_real_score_file(&path) {
                            found = Some(path);
                        }
                    }
                }
            }
        }
        if let Some(path) = found {
            files.push((table.key.to_string(), path));
        }
    }
    FoundScores { files }
}

fn import_found_scores(c: &Rc<Ctx>, found: FoundScores) {
    if found.files.is_empty() {
        c.message(
            "No score files found",
            "Set each game file in the Game Library first. The launcher looks beside each game file and in the ShanghaiAlice folder in AppData.",
        );
        return;
    }
    let backup = {
        let state = c.onecc.borrow_mut();
        match onecc::create_import_backup(&state.save) {
            Ok(path) => path,
            Err(e) => {
                drop(state);
                c.message(
                    "Score import cancelled",
                    &format!("The tracker backup could not be created, so nothing was imported.\n\n{e}"),
                );
                return;
            }
        }
    };
    let mut imported = 0usize;
    let mut new_clears = 0usize;
    let mut already_marked = 0usize;
    let mut notes_kept = 0usize;
    let mut continued_skipped = 0usize;
    let mut errors = Vec::new();
    {
        let mut state = c.onecc.borrow_mut();
        for (key, path) in &found.files {
            match crate::scorefile::import_score_file(path, &mut state.save) {
                Ok(summary) => {
                    imported += 1;
                    new_clears += summary.new_clears;
                    already_marked += summary.already_marked;
                    notes_kept += summary.notes_kept;
                    continued_skipped += summary.continued_skipped;
                }
                Err(e) => errors.push(format!("{} ({}): {e}", onecc::title(key), path.display())),
            }
        }
    }
    if imported == 0 {
        onecc::discard_import_backup(&backup);
        reload(c);
        c.message(
            "Score import failed",
            &format!("{}\n\nNothing was imported, so the tracker did not change.", errors.join("\n")),
        );
        return;
    }
    let saved = c.onecc.borrow().save.store();
    reload(c);
    let mut lines = vec![
        format!("Imported {imported} score file{}.", if imported == 1 { "" } else { "s" }),
        format!("New 1CC clears: {new_clears}"),
    ];
    if already_marked > 0 {
        lines.push(format!("Already marked: {already_marked}"));
    }
    if notes_kept > 0 {
        lines.push(format!("Custom notes kept: {notes_kept}"));
    }
    if continued_skipped > 0 {
        lines.push(format!("Skipped (continued run): {continued_skipped}"));
    }
    if !errors.is_empty() {
        lines.push(String::new());
        lines.push("Could not import:".to_string());
        lines.extend(errors);
    }
    lines.push(String::new());
    lines.push(format!("Backup saved before import:\n{}", backup.path().display()));
    let msg = lines.join("\n");
    match saved {
        Ok(()) => c.message("Score files imported", &msg),
        Err(e) => c.message("Score files imported", &format!("{msg}\n\nWarning: the tracker data could not be saved: {e}")),
    }
}

fn push_stats(api: &OneccApi, state: &OneccState) {
    let (cleared, total, complete) = state.totals();
    let shown = onecc::TABLES.iter().filter(|t| !state.hidden.contains(t.key)).count() as i32;
    api.set_total_cleared(cleared);
    api.set_total_cells(total);
    api.set_games_complete(complete);
    api.set_total_games(shown);
    push_suggestions(api, state);
}

/// Recomputes the data shown on the Stats tab across every game.
fn push_full_stats(c: &Ctx) {
    let state = c.onecc.borrow();
    let save = &state.save;
    let mut cleared_total = 0i32;
    let mut total_cells = 0i32;
    let mut complete = 0i32;
    let mut started = 0i32;
    let mut shown_games = 0i32;
    let mut games = Vec::with_capacity(onecc::TABLES.len());
    for table in onecc::TABLES.iter().filter(|t| !state.hidden.contains(t.key)) {
        shown_games += 1;
        let total = OneccState::total_of(table);
        let cleared = save.cleared_count(table.key) as i32;
        let is_complete = total > 0 && cleared == total;
        let is_started = cleared > 0;
        cleared_total += cleared;
        total_cells += total;
        if is_complete {
            complete += 1;
        }
        if is_started {
            started += 1;
        }
        games.push(StatGame {
            key: table.key.into(),
            title: onecc::title(table.key).into(),
            cleared,
            total,
            progress: if total > 0 { cleared as f32 / total as f32 } else { 0.0 },
            complete: is_complete,
            started: is_started,
        });
    }
    let mut terms_left = Vec::new();
    let mut terms_right = Vec::new();
    let terms = if state.hidden.is_empty() { save.term_counts() } else { save.term_counts_excluding(&state.hidden) };
    for (i, (name, count)) in terms.into_iter().enumerate() {
        let term = StatTerm {
            name: name.into(),
            count: count as i32,
            accent: name == onecc::CLEAR_LABEL,
        };
        if i % 2 == 0 {
            terms_left.push(term);
        } else {
            terms_right.push(term);
        }
    }
    let overall = if total_cells > 0 { cleared_total as f32 / total_cells as f32 } else { 0.0 };
    let api = c.app.global::<StatsApi>();
    api.set_terms_left(super::model(terms_left));
    api.set_terms_right(super::model(terms_right));
    api.set_games(super::model(games));
    api.set_total_cleared(cleared_total);
    api.set_total_cells(total_cells);
    api.set_games_complete(complete);
    api.set_games_started(started);
    api.set_total_games(shown_games);
    api.set_overall_percent((overall * 100.0).round() as i32);
    api.set_overall(overall);
    let notes = if state.hidden.is_empty() { save.note_count() } else { save.note_count_excluding(&state.hidden) };
    api.set_custom_notes(notes as i32);
}

/// Refreshes the Stats tab from the current tracker state.
pub fn refresh_stats(c: &Ctx) {
    c.onecc.borrow_mut().hidden = ThemeSettings::load().hidden_games.into_iter().collect();
    push_full_stats(c);
}

fn sync_undo_enabled(c: &Rc<Ctx>) {
    c.app.global::<OneccApi>().set_can_undo_import(onecc::has_import_backup());
}

pub fn setup(c: &Rc<Ctx>) {
    reload(c);
    c.app.global::<OneccApi>().on_set_cell_text(|game, row, col, text| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let saved = {
            let mut state = c.onecc.borrow_mut();
            state.set_text(game, row, col, text.as_str());
            state.save.store()
        };
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        {
            let state = c.onecc.borrow();
            push_stats(&api, &state);
        }
        push_full_stats(&c);
    });
    c.app.global::<OneccApi>().on_suggestion_clicked(|key, shot, difficulty| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let Some(game) = onecc::TABLES.iter().position(|t| t.key == key.as_str()) else { return };
        let table = &onecc::TABLES[game];
        let (Some(row), Some(col)) = (
            table.shots.iter().position(|s| *s == shot.as_str()),
            table.difficulties.iter().position(|d| *d == difficulty.as_str()),
        )
        else {
            return;
        };
        api.set_jump_game(-1);
        api.set_jump_row(-1);
        api.set_jump_col(-1);
        let (save_error, exposed) = {
            let mut state = c.onecc.borrow_mut();
            let mut changed = false;
            if state.filter != 0 || !state.search.is_empty() || !state.visible.contains(&game) {
                state.filter = 0;
                state.search.clear();
                changed = true;
            }
            let mut save_error = None;
            if state.save.collapsed.remove(table.key) {
                save_error = state.save.store().err();
                changed = true;
            }
            if changed {
                let model = state.rebuild();
                api.set_filter(0);
                api.set_search("".into());
                api.set_games(model);
            }
            let exposed = state.visible.iter().position(|&real| real == game);
            (save_error, exposed)
        };
        if let Some(e) = save_error {
            eprintln!("could not save clear tracker data: {e}");
        }
        let Some(exposed) = exposed else { return };
        set_selection(&api, Some((exposed as i32, row as i32, col as i32)));
        api.set_jump_game(exposed as i32);
        api.set_jump_row(row as i32);
        api.set_jump_col(col as i32);
        api.set_jump_tick(api.get_jump_tick().wrapping_add(1));
    });
    c.app.global::<OneccApi>().on_move_selection(|dx, dy| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let state = c.onecc.borrow();
        move_selection(&state, &api, dx, dy);
    });
    c.app.global::<OneccApi>().on_accept_selection(|| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let Some((game, row, col)) = current_selection(&api) else { return };
        let state = c.onecc.borrow();
        let Some(&real) = state.visible.get(game as usize) else { return };
        let Some(table) = onecc::TABLES.get(real) else { return };
        if state.save.collapsed.contains(table.key) { return; }
        drop(state);
        api.set_edit_game(game);
        api.set_edit_row(row);
        api.set_edit_col(col);
    });
    c.app.global::<OneccApi>().on_toggle_game(|game| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let selection = current_selection(&api);
        let saved = {
            let mut state = c.onecc.borrow_mut();
            if state.toggle_game(game) {
                Some(state.save.store())
            } else {
                None
            }
        };
        if let Some(Err(e)) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        if !selection_is_expanded(&state, selection) {
            set_selection(&api, first_expanded(&state));
        }
    });
    c.app.global::<OneccApi>().on_set_all_collapsed(|collapsed| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        api.set_jump_game(-1);
        api.set_jump_row(-1);
        api.set_jump_col(-1);
        let (model, saved) = {
            let mut state = c.onecc.borrow_mut();
            state.set_all_collapsed(collapsed);
            let model = state.rebuild();
            (model, state.save.store())
        };
        api.set_games(model);
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        set_selection(&api, first_expanded(&state));
        push_stats(&api, &state);
    });
    c.app.global::<OneccApi>().on_filter_changed(|filter| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        api.set_jump_game(-1);
        api.set_jump_row(-1);
        api.set_jump_col(-1);
        api.set_filter(filter);
        let model = {
            let mut state = c.onecc.borrow_mut();
            state.filter = filter;
            state.rebuild()
        };
        api.set_games(model);
        let state = c.onecc.borrow();
        set_selection(&api, first_expanded(&state));
    });
    c.app.global::<OneccApi>().on_search_changed(|search| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        api.set_jump_game(-1);
        api.set_jump_row(-1);
        api.set_jump_col(-1);
        api.set_search(search.clone());
        let model = {
            let mut state = c.onecc.borrow_mut();
            state.search = search.to_string();
            state.rebuild()
        };
        api.set_games(model);
        let state = c.onecc.borrow();
        set_selection(&api, first_expanded(&state));
    });
    c.app.global::<OneccApi>().on_import_score(|| {
        let start = dirs::document_dir();
        std::thread::spawn(move || {
            let picked = filepicker::pick_blocking(
                "Select a Touhou score file (scorethXX.dat or score.dat)",
                &["*.dat"],
                "Touhou score files",
                start.as_deref(),
            );
            post(move |c| match picked {
                Picked::File(path) => import_score_file(c, &path),
                Picked::Cancelled => {}
                Picked::Unavailable => c.message("No file chooser available", "The file dialog could not be opened."),
            });
        });
    });
    c.app.global::<OneccApi>().on_import_all_scores(|| {
        std::thread::spawn(move || {
            let found = find_score_files();
            post(move |c| import_found_scores(c, found));
        });
    });
    c.app.global::<OneccApi>().on_undo_import(|| {
        let c = ctx();
        match onecc::restore_import_backup() {
            Ok(backup) => {
                reload(&c);
                c.message(
                    "Last import undone",
                    &format!(
                        "The tracker was restored to how it was before the last score import.\n\nBackup used:\n{}",
                        backup.display()
                    ),
                );
            }
            Err(e) => {
                sync_undo_enabled(&c);
                c.message("Undo failed", &e);
            }
        }
    });
    c.app.global::<OneccApi>().on_pin_suggestion(|key, shot, difficulty| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let Some(table) = onecc::table(key.as_str()) else { return };
        if !table.shots.contains(&shot.as_str()) || !table.difficulties.contains(&difficulty.as_str()) {
            return;
        }
        let saved = {
            let mut state = c.onecc.borrow_mut();
            let same = state
                .save
                .pinned
                .as_ref()
                .is_some_and(|p| p.matches(key.as_str(), shot.as_str(), difficulty.as_str()));
            if same {
                state.save.pinned = None;
            } else {
                let cell = onecc::CellRef::new(key.as_str(), shot.as_str(), difficulty.as_str());
                state.save.dismissed.remove(&cell);
                state.save.pinned = Some(cell);
            }
            state.save.store()
        };
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        push_suggestions(&api, &state);
    });
    c.app.global::<OneccApi>().on_unpin_goal(|| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let saved = {
            let mut state = c.onecc.borrow_mut();
            state.save.pinned = None;
            state.save.store()
        };
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        push_suggestions(&api, &state);
    });
    c.app.global::<OneccApi>().on_suggestion_hidden(|key, shot, difficulty| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let Some(table) = onecc::table(key.as_str()) else { return };
        if !table.shots.contains(&shot.as_str()) || !table.difficulties.contains(&difficulty.as_str()) {
            return;
        }
        let saved = {
            let mut state = c.onecc.borrow_mut();
            if state.save.get(key.as_str(), shot.as_str(), difficulty.as_str()).trim().is_empty() {
                state.save.dismissed.insert(onecc::CellRef::new(
                    key.as_str(),
                    shot.as_str(),
                    difficulty.as_str(),
                ));
            }
            state.save.store()
        };
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        push_suggestions(&api, &state);
    });
    c.app.global::<OneccApi>().on_reset_hidden_suggestions(|| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        let saved = {
            let mut state = c.onecc.borrow_mut();
            state.save.dismissed.clear();
            state.save.store()
        };
        if let Err(e) = saved {
            eprintln!("could not save clear tracker data: {e}");
        }
        let state = c.onecc.borrow();
        push_suggestions(&api, &state);
    });
    c.app.global::<OneccApi>().on_suggestion_filter_changed(|label| {
        let c = ctx();
        let api = c.app.global::<OneccApi>();
        if !OneccState::valid_filter(label.as_str()) {
            return;
        }
        {
            let mut state = c.onecc.borrow_mut();
            state.suggestion_filter = label.to_string();
        }
        let state = c.onecc.borrow();
        push_suggestions(&api, &state);
    });
    c.app.global::<OneccApi>().on_export_open(|| {
        let c = ctx();
        let api = c.app.global::<ExportApi>();
        let rows: Vec<ExportRow> = {
            let state = c.onecc.borrow();
            onecc::TABLES
                .iter()
                .filter(|table| !state.hidden.contains(table.key))
                .filter_map(|table| {
                    let cleared = state.save.cleared_count(table.key);
                    if cleared == 0 {
                        return None;
                    }
                    Some(ExportRow {
                        key: table.key.to_string(),
                        title: onecc::title(table.key),
                        cleared: cleared as i32,
                        total: OneccState::total_of(table),
                        selected: true,
                    })
                })
                .collect()
        };
        if rows.is_empty() {
            c.message("No clears to export", "Mark some clears in the tracker before exporting.");
            return;
        }
        {
            let mut state = c.onecc.borrow_mut();
            state.export_games = rows;
        }
        let state = c.onecc.borrow();
        push_export(&api, &state);
        api.set_open(true);
    });
    let export = c.app.global::<ExportApi>();
    export.on_toggle(|key| {
        let c = ctx();
        let api = c.app.global::<ExportApi>();
        {
            let mut state = c.onecc.borrow_mut();
            if let Some(row) = state.export_games.iter_mut().find(|g| g.key == key.as_str()) {
                row.selected = !row.selected;
            }
        }
        let state = c.onecc.borrow();
        push_export(&api, &state);
    });
    export.on_select_all(|all| {
        let c = ctx();
        let api = c.app.global::<ExportApi>();
        {
            let mut state = c.onecc.borrow_mut();
            for row in &mut state.export_games {
                row.selected = all;
            }
        }
        let state = c.onecc.borrow();
        push_export(&api, &state);
    });
    export.on_cancel(|| {
        ctx().app.global::<ExportApi>().set_open(false);
    });
    export.on_confirm(|| {
        let c = ctx();
        let api = c.app.global::<ExportApi>();
        let keys: BTreeSet<String> = {
            let state = c.onecc.borrow();
            state
                .export_games
                .iter()
                .filter(|g| g.selected)
                .map(|g| g.key.clone())
                .collect()
        };
        if keys.is_empty() {
            return;
        }
        let (text, count) = {
            let state = c.onecc.borrow();
            onecc::export_clears_text(&state.save, &keys)
        };
        api.set_open(false);
        let start = dirs::document_dir();
        std::thread::spawn(move || {
            let picked = filepicker::save_blocking(
                "Export clears to a text file",
                "mukyu-clears.txt",
                &["*.txt"],
                "Text files",
                start.as_deref(),
            );
            post(move |c| match picked {
                Picked::File(path) => {
                    let path = if path.extension().is_none() { path.with_extension("txt") } else { path };
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => c.message(
                            "Clears exported",
                            &format!(
                                "Exported {count} clear{} to:\n{}",
                                if count == 1 { "" } else { "s" },
                                path.display()
                            ),
                        ),
                        Err(e) => c.message("Export failed", &format!("Could not write the text file: {e}")),
                    }
                }
                Picked::Cancelled => {}
                Picked::Unavailable => c.message(
                    "No file chooser available",
                    "The save dialog could not be opened.",
                ),
            });
        });
    });
}

/// Import one-credit clears from a Touhou score file into the tracker.
fn import_score_file(c: &Rc<Ctx>, path: &std::path::Path) {
    let (backup, result) = {
        let mut state = c.onecc.borrow_mut();
        let backup = match onecc::create_import_backup(&state.save) {
            Ok(path) => path,
            Err(e) => {
                drop(state);
                c.message(
                    "Score import cancelled",
                    &format!("The tracker backup could not be created, so nothing was imported.\n\n{e}"),
                );
                return;
            }
        };
        let result = crate::scorefile::import_score_file(path, &mut state.save);
        (backup, result)
    };
    match result {
        Ok(summary) => {
            let saved = c.onecc.borrow().save.store();
            reload(c);
            let msg = format!(
                "{}\n\nBackup saved before import:\n{}",
                summary.message(),
                backup.path().display()
            );
            match saved {
                Ok(()) => c.message("Score file imported", &msg),
                Err(e) => c.message("Score file imported", &format!("{msg}\n\nWarning: the tracker data could not be saved: {e}")),
            }
        }
        Err(e) => {
            onecc::discard_import_backup(&backup);
            reload(c);
            c.message(
                "Score file import failed",
                &format!("{e}\n\nNothing was imported, so the tracker did not change."),
            );
        }
    }
}

/// Re-reads `onecc.json`; also used when the tab becomes visible so edits made
/// outside the launcher show up.
pub fn reload(c: &Rc<Ctx>) {
    let previous_filter = c.onecc.borrow().suggestion_filter.clone();
    let mut state = OneccState::load();
    if OneccState::valid_filter(&previous_filter) {
        state.suggestion_filter = previous_filter;
    }
    let model = state.rebuild();
    let api = c.app.global::<OneccApi>();
    api.set_filter(0);
    api.set_search("".into());
    api.set_games(model);
    api.set_can_undo_import(onecc::has_import_backup());
    api.set_edit_game(-1);
    api.set_edit_row(-1);
    api.set_edit_col(-1);
    api.set_jump_game(-1);
    api.set_jump_row(-1);
    api.set_jump_col(-1);
    set_selection(&api, first_expanded(&state));
    push_stats(&api, &state);
    *c.onecc.borrow_mut() = state;
    let export = c.app.global::<ExportApi>();
    export.set_open(false);
    export.set_games(super::model(Vec::<ExportGame>::new()));
    export.set_selected_count(0);
    push_full_stats(c);
}
