//! Clear tracker: games, shot types and difficulties, plus the on-disk save file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::games;
use crate::paths;
use crate::util;

/// Label that counts as a full clear (compared case-insensitively and stored
/// in this canonical form).
pub const CLEAR_LABEL: &str = "1CC";
/// Longest custom label we keep, in characters.
pub const MAX_LABEL_CHARS: usize = 32;

pub struct GameTable {
    pub key: &'static str,
    pub row_label: &'static str,
    pub difficulties: &'static [&'static str],
    pub shots: &'static [&'static str],
}

const ROW_SHOT: &str = "Shot type";
const ROW_CHAR: &str = "Character";
const ROW_ROUTE: &str = "Route";

const STANDARD: &[&str] = &["Easy", "Normal", "Hard", "Lunatic", "Extra"];
const NO_EXTRA: &[&str] = &["Easy", "Normal", "Hard", "Lunatic"];
const PCB: &[&str] = &["Easy", "Normal", "Hard", "Lunatic", "Extra", "Phantasm"];

const TH6_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Marisa A", "Marisa B"];
const TH7_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Marisa A", "Marisa B", "Sakuya A", "Sakuya B"];
const TH8_SHOTS: &[&str] = &[
    "Reimu & Yukari",
    "Marisa & Alice",
    "Sakuya & Remilia",
    "Youmu & Yuyuko",
    "Reimu",
    "Yukari",
    "Marisa",
    "Alice",
    "Sakuya",
    "Remilia",
    "Youmu",
    "Yuyuko",
];
const TH9_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Sakuya", "Youmu", "Reisen", "Komachi", "Aya", "Medicine", "Yuuka", "Eiki", "Cirno",
    "Mystia", "Tewi", "Lyrica", "Merlin", "Lunasa",
];
const TH10_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Reimu C", "Marisa A", "Marisa B", "Marisa C"];
const TH11_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Reimu C", "Marisa A", "Marisa B", "Marisa C"];
const TH12_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Marisa A", "Marisa B", "Sanae A", "Sanae B"];
const TH13_SHOTS: &[&str] = &["Reimu", "Marisa", "Sanae", "Youmu"];
const TH14_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Marisa A", "Marisa B", "Sakuya A", "Sakuya B"];
const TH15_SHOTS: &[&str] = &[
    "Reimu Pointdevice",
    "Reimu Legacy",
    "Marisa Pointdevice",
    "Marisa Legacy",
    "Sanae Pointdevice",
    "Sanae Legacy",
    "Reisen Pointdevice",
    "Reisen Legacy",
];
const TH16_SHOTS: &[&str] = &[
    "Reimu Spring",
    "Reimu Summer",
    "Reimu Autumn",
    "Reimu Winter",
    "Marisa Spring",
    "Marisa Summer",
    "Marisa Autumn",
    "Marisa Winter",
    "Cirno Spring",
    "Cirno Summer",
    "Cirno Autumn",
    "Cirno Winter",
    "Aya Spring",
    "Aya Summer",
    "Aya Autumn",
    "Aya Winter",
];
const TH17_SHOTS: &[&str] = &[
    "Reimu Wolf",
    "Reimu Otter",
    "Reimu Eagle",
    "Marisa Wolf",
    "Marisa Otter",
    "Marisa Eagle",
    "Youmu Wolf",
    "Youmu Otter",
    "Youmu Eagle",
];
const TH18_SHOTS: &[&str] = &["Reimu", "Marisa", "Sakuya", "Sanae"];
const TH19_SHOTS: &[&str] = &["Reimu", "Marisa", "Sanae", "Ran", "Aunn", "Nazrin", "Seiran", "Rin", "Tsukasa", "Mamizou"];
/// Touhou 20: each character can clear with any of the eight Incident Stones,
/// so every character x stone combination gets its own row.
const TH20_SHOTS: &[&str] = &[
    "Reimu Scarlet Devil",
    "Reimu Creature Red",
    "Reimu Snow Blossom",
    "Reimu Blue Season",
    "Reimu Yellow Subterranean",
    "Reimu Imperishable Moon",
    "Reimu Beast Hardiness",
    "Reimu Shintoism Wind",
    "Marisa Scarlet Devil",
    "Marisa Creature Red",
    "Marisa Snow Blossom",
    "Marisa Blue Season",
    "Marisa Yellow Subterranean",
    "Marisa Imperishable Moon",
    "Marisa Beast Hardiness",
    "Marisa Shintoism Wind",
];

const TH1_SHOTS: &[&str] = &["Jigoku Route", "Makai Route"];
const TH2_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Reimu C"];
const TH3_SHOTS: &[&str] = &[
    "Reimu", "Mima", "Marisa", "Ellen", "Kotohime", "Kana", "Rikako", "Chiyuri", "Yumemi",
];
const TH4_SHOTS: &[&str] = &["Reimu A", "Reimu B", "Marisa A", "Marisa B"];
const TH5_SHOTS: &[&str] = &["Reimu", "Marisa", "Mima", "Yuuka"];

const TH75_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Sakuya", "Alice", "Patchouli", "Youmu", "Remilia", "Yuyuko", "Yukari", "Suika",
    "Meiling",
];
const TH105_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Sakuya", "Alice", "Patchouli", "Youmu", "Remilia", "Yuyuko", "Yukari", "Suika",
    "Reisen", "Aya", "Komachi", "Iku", "Tenshi",
];
const TH123_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Alice", "Patchouli", "Sanae", "Cirno", "Meiling", "Utsuho", "Suwako", "Sakuya",
    "Youmu", "Remilia", "Yuyuko", "Yukari", "Suika", "Reisen", "Aya", "Komachi", "Iku", "Tenshi",
];
const TH135_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Ichirin", "Byakuren", "Futo", "Miko", "Nitori", "Koishi", "Mamizou", "Kokoro",
];
const TH145_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Ichirin", "Byakuren", "Futo", "Miko", "Nitori", "Koishi", "Mamizou", "Kokoro",
    "Mokou", "Shinmyoumaru", "Kasen", "Sumireko",
];
const TH155_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Ichirin", "Byakuren", "Futo", "Miko", "Nitori", "Koishi", "Mamizou", "Kokoro",
    "Mokou", "Shinmyoumaru", "Kasen", "Sumireko", "Reisen", "Doremy", "Tenshi", "Yukari", "Joon",
];
const TH175_SHOTS: &[&str] = &[
    "Reimu", "Marisa", "Kanako", "Murasa", "Joon & Shion", "Flandre", "Yuuma",
];

const TH128_SHOTS: &[&str] = &[
    "Cirno A1", "Cirno A2", "Cirno B1", "Cirno B2", "Cirno C1", "Cirno C2",
];
const TH95_SHOTS: &[&str] = &["Aya"];
const TH125_SHOTS: &[&str] = &["Aya", "Hatate"];
const TH143_SHOTS: &[&str] = &["Seija"];
const TH165_SHOTS: &[&str] = &["Sumireko"];
const TH185_SHOTS: &[&str] = &["Marisa"];

const STB_LEVELS: &[&str] = &[
    "Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8", "Level 9",
    "Level 10", "EX",
];
const DS_LEVELS: &[&str] = &[
    "Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8", "Level 9",
    "Level 10", "Level 11", "Level 12", "EX", "Spoiler",
];
const ISC_LEVELS: &[&str] = &[
    "Day 1", "Day 2", "Day 3", "Day 4", "Day 5", "Day 6", "Day 7", "Day 8", "Day 9", "Last Day",
];
const VD_LEVELS: &[&str] = &["Normal Week", "Wrong Week", "Nightmare Week", "Diary"];
const BM_LEVELS: &[&str] = &[
    "Tutorial", "1st Market", "2nd Market", "3rd Market", "4th Market", "5th Market", "6th Market",
    "End of Market", "Challenge",
];

/// Every built-in game except Touhou 6 New Classic, in release order.
pub const TABLES: &[GameTable] = &[
    GameTable { key: "th1", row_label: ROW_SHOT, difficulties: NO_EXTRA, shots: TH1_SHOTS },
    GameTable { key: "th2", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH2_SHOTS },
    GameTable { key: "th3", row_label: ROW_SHOT, difficulties: NO_EXTRA, shots: TH3_SHOTS },
    GameTable { key: "th4", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH4_SHOTS },
    GameTable { key: "th5", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH5_SHOTS },
    GameTable { key: "th6", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH6_SHOTS },
    GameTable { key: "th7", row_label: ROW_SHOT, difficulties: PCB, shots: TH7_SHOTS },
    GameTable { key: "th7.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH75_SHOTS },
    GameTable { key: "th8", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH8_SHOTS },
    GameTable { key: "th9", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH9_SHOTS },
    GameTable { key: "th9.5", row_label: ROW_CHAR, difficulties: STB_LEVELS, shots: TH95_SHOTS },
    GameTable { key: "th10", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH10_SHOTS },
    GameTable { key: "th10.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH105_SHOTS },
    GameTable { key: "th11", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH11_SHOTS },
    GameTable { key: "th12", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH12_SHOTS },
    GameTable { key: "th12.3", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH123_SHOTS },
    GameTable { key: "th12.5", row_label: ROW_CHAR, difficulties: DS_LEVELS, shots: TH125_SHOTS },
    GameTable { key: "th12.8", row_label: ROW_ROUTE, difficulties: STANDARD, shots: TH128_SHOTS },
    GameTable { key: "th13", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH13_SHOTS },
    GameTable { key: "th13.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH135_SHOTS },
    GameTable { key: "th14", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH14_SHOTS },
    GameTable { key: "th14.3", row_label: ROW_CHAR, difficulties: ISC_LEVELS, shots: TH143_SHOTS },
    GameTable { key: "th14.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH145_SHOTS },
    GameTable { key: "th15", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH15_SHOTS },
    GameTable { key: "th15.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH155_SHOTS },
    GameTable { key: "th16", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH16_SHOTS },
    GameTable { key: "th16.5", row_label: ROW_CHAR, difficulties: VD_LEVELS, shots: TH165_SHOTS },
    GameTable { key: "th17", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH17_SHOTS },
    GameTable { key: "th17.5", row_label: ROW_CHAR, difficulties: NO_EXTRA, shots: TH175_SHOTS },
    GameTable { key: "th18", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH18_SHOTS },
    GameTable { key: "th18.5", row_label: ROW_CHAR, difficulties: BM_LEVELS, shots: TH185_SHOTS },
    GameTable { key: "th19", row_label: ROW_SHOT, difficulties: NO_EXTRA, shots: TH19_SHOTS },
    GameTable { key: "th20", row_label: ROW_SHOT, difficulties: STANDARD, shots: TH20_SHOTS },
];

pub fn table(key: &str) -> Option<&'static GameTable> {
    TABLES.iter().find(|t| t.key == key)
}

/// Touhou 16 has no Extra subshot choice, so one Extra cell covers each
/// character's four seasonal rows.
pub const TH16_EXTRA_SPAN: usize = 4;

/// Number of tracker rows that one Extra cell covers on this table.
pub fn extra_span(table: &GameTable) -> usize {
    if table.key == "th16" {
        TH16_EXTRA_SPAN
    } else {
        1
    }
}

/// Number of real cells shown for a game (merged Extra cells count once).
pub fn cell_count(table: &GameTable) -> usize {
    let total = table.shots.len() * table.difficulties.len();
    let span = extra_span(table);
    if span > 1 && table.difficulties.contains(&"Extra") {
        total.saturating_sub((table.shots.len() / span) * (span - 1))
    } else {
        total
    }
}

/// First seasonal row for the character that owns `shot` on Touhou 16.
pub fn extra_primary_shot(key: &str, shot: &str) -> Option<&'static str> {
    if key != "th16" {
        return None;
    }
    let row = TH16_SHOTS.iter().position(|s| *s == shot)?;
    Some(TH16_SHOTS[(row / TH16_EXTRA_SPAN) * TH16_EXTRA_SPAN])
}

/// Shot types or characters for random shot picks, including Touhou 6 New
/// Classic, which is not in the clear tracker.
pub fn shot_types(key: &str) -> Option<&'static [&'static str]> {
    if let Some(table) = table(key) {
        return Some(table.shots);
    }
    match key {
        "th6nc" => Some(TH6_SHOTS),
        _ => None,
    }
}

pub fn title(key: &str) -> String {
    games::GAMES.iter().find(|g| g.key == key).map(|g| g.title.to_string()).unwrap_or_else(|| key.to_string())
}

/// A single tracker cell, used for pinned goals and hidden suggestions.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellRef {
    pub key: String,
    pub shot: String,
    pub difficulty: String,
}

impl CellRef {
    pub fn new(key: &str, shot: &str, difficulty: &str) -> Self {
        Self { key: key.to_string(), shot: shot.to_string(), difficulty: difficulty.to_string() }
    }

    pub fn matches(&self, key: &str, shot: &str, difficulty: &str) -> bool {
        self.key == key && self.shot == shot && self.difficulty == difficulty
    }
}

/// A missing clear suggested from the player's own table entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextClear {
    pub key: &'static str,
    pub shot: &'static str,
    pub difficulty: &'static str,
}

/// Suggests up to `limit` empty cells that are close to clears already in the
/// table. It looks only at recognised clear terms in `save`:
/// - the next difficulty on the same row of a game (for example Normal to Hard);
/// - the same difficulty on another game of the same table style, preferring a
///   missing game between two games the player already cleared on that difficulty.
/// Empty cells on hidden games are not suggested, and games/suggestions already
/// used are skipped so the list stays varied.
#[allow(dead_code)]
pub fn next_clears(save: &OneccSave, hidden: &BTreeSet<String>, limit: usize) -> Vec<NextClear> {
    next_clears_filtered(save, hidden, limit, None, &BTreeSet::new())
}

/// Same as [`next_clears`], with an optional difficulty filter and hidden cells.
pub fn next_clears_filtered(
    save: &OneccSave,
    hidden: &BTreeSet<String>,
    limit: usize,
    difficulty: Option<&str>,
    dismissed: &BTreeSet<CellRef>,
) -> Vec<NextClear> {
    if limit == 0 {
        return Vec::new();
    }
    let active: Vec<(usize, &'static GameTable)> = TABLES
        .iter()
        .enumerate()
        .filter(|(_, table)| !hidden.contains(table.key))
        .collect();

    // Peer games are grouped by row style and difficulty, so a shot-type
    // shooter does not suggest a character game and the other way around.
    let mut peers: BTreeMap<(&'static str, &'static str), BTreeSet<usize>> = BTreeMap::new();
    let mut game_clears: BTreeMap<usize, usize> = BTreeMap::new();
    let mut row_clears: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut cleared_diffs: BTreeSet<(usize, &'static str)> = BTreeSet::new();
    for &(ti, table) in &active {
        let mut total = 0usize;
        for (ri, shot) in table.shots.iter().enumerate() {
            let mut row_total = 0usize;
            for &diff in table.difficulties {
                if is_clear(save.get(table.key, shot, diff)) {
                    total += 1;
                    row_total += 1;
                    cleared_diffs.insert((ti, diff));
                    peers.entry((table.row_label, diff)).or_default().insert(ti);
                }
            }
            row_clears.insert((ti, ri), row_total);
        }
        game_clears.insert(ti, total);
    }

    struct Candidate {
        score: i64,
        same_diff: bool,
        ti: usize,
        ri: usize,
        ci: usize,
        key: &'static str,
        shot: &'static str,
        difficulty: &'static str,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    for &(ti, table) in &active {
        let game_total = game_clears.get(&ti).copied().unwrap_or(0) as i64;
        for (ri, shot) in table.shots.iter().enumerate() {
            let row_total = row_clears.get(&(ti, ri)).copied().unwrap_or(0) as i64;
            for (ci, &diff) in table.difficulties.iter().enumerate() {
                if !save.get(table.key, shot, diff).trim().is_empty() {
                    continue;
                }
                let span = extra_span(table);
                if span > 1 && diff == "Extra" && ri % span != 0 {
                    continue;
                }
                if difficulty.is_some_and(|wanted| wanted != diff) {
                    continue;
                }
                if dismissed.iter().any(|cell| cell.matches(table.key, shot, diff)) {
                    continue;
                }

                // Next difficulty on the same row of a game already cleared.
                if ci > 0 {
                    let prev = table.difficulties[ci - 1];
                    if is_clear(save.get(table.key, shot, prev)) {
                        let score = 800 + game_total.min(30) + (ci as i64) * 2 + row_total.min(4) * 4;
                        candidates.push(Candidate {
                            score,
                            same_diff: false,
                            ti,
                            ri,
                            ci,
                            key: table.key,
                            shot,
                            difficulty: diff,
                        });
                    }
                }

                // Same difficulty on another game of the same table style.
                let Some(peer_set) = peers.get(&(table.row_label, diff)) else { continue };
                let others: Vec<usize> = peer_set.iter().copied().filter(|&p| p != ti).collect();
                if others.is_empty() || cleared_diffs.contains(&(ti, diff)) {
                    continue;
                }
                let n = others.len() as i64;
                let min_peer = *others.iter().min().unwrap();
                let max_peer = *others.iter().max().unwrap();
                let base = if n >= 2 { 700 + 80 * n } else { 350 + 40 * n };
                let familiarity = if game_total > 0 { 30 } else { 0 };
                let proximity = if n >= 2 && ti > min_peer && ti < max_peer {
                    // Prefer filling a hole between two clears, closest to the
                    // later one (for example Hard on 7 and 11 -> try 10).
                    80 - ((max_peer - ti) as i64 * 5).min(70)
                } else if ti > max_peer {
                    (60 - ((ti - max_peer) as i64 * 10)).max(0)
                } else {
                    (40 - ((min_peer - ti) as i64 * 10)).max(0)
                };
                let score = base + familiarity + proximity + row_total.min(3) * 25;
                candidates.push(Candidate {
                    score,
                    same_diff: true,
                    ti,
                    ri,
                    ci,
                    key: table.key,
                    shot,
                    difficulty: diff,
                });
            }
        }
    }

    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(a.ti.cmp(&b.ti))
            .then(a.ri.cmp(&b.ri))
            .then(a.ci.cmp(&b.ci))
    });
    let mut out = Vec::new();
    let mut used_games: BTreeSet<usize> = BTreeSet::new();
    let mut used_same_diffs: BTreeSet<&'static str> = BTreeSet::new();
    for c in candidates {
        if out.len() >= limit {
            break;
        }
        if used_games.contains(&c.ti) {
            continue;
        }
        if c.same_diff && used_same_diffs.contains(c.difficulty) {
            continue;
        }
        used_games.insert(c.ti);
        if c.same_diff {
            used_same_diffs.insert(c.difficulty);
        }
        out.push(NextClear {
            key: c.key,
            shot: c.shot,
            difficulty: c.difficulty,
        });
    }
    out
}

/// Shmup clear and challenge terms that light a cell up and count as clears.
/// The first entry of each row is the canonical spelling stored in the save
/// file; the rest are accepted aliases, compared lowercase with whitespace
/// collapsed.
const CLEAR_TERMS: &[(&str, &[&str])] = &[
    ("1CC", &["1cc", "1 cc", "one credit clear"]),
    // "1LC" (one life clear) means the same as no miss, so it maps to NM too.
    ("NM", &["nm", "no miss", "no-miss", "nomiss", "1lc", "one life clear"]),
    ("NB", &["nb", "no bomb", "no-bomb", "nobomb"]),
    (
        "NMNB",
        &[
            "nmnb",
            "no miss no bomb",
            "no-miss no-bomb",
            "nomiss nobomb",
            "no miss, no bomb",
            "nm/nb",
            "nm+nb",
            "nm nb",
        ],
    ),
    ("NN", &["nn"]),
    ("NNN", &["nnn", "no miss no bomb no focus", "nmnb nf", "nm nb nf", "nmnbnf"]),
];

fn clean_key(text: &str) -> String {
    text.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn canonical_term(cleaned: &str) -> Option<&'static str> {
    CLEAR_TERMS.iter().find(|(_, aliases)| aliases.contains(&cleaned)).map(|(name, _)| *name)
}

/// Clean up user-entered text: trim it, cap its length and canonicalise known
/// clear terms ("no miss" -> "NM", "1cc" -> "1CC", and so on).
pub fn normalize_label(text: &str) -> String {
    let trimmed: String = text.trim().chars().take(MAX_LABEL_CHARS).collect();
    let cleaned = clean_key(&trimmed);
    if let Some(canon) = canonical_term(&cleaned) {
        canon.to_string()
    } else {
        trimmed
    }
}

/// 0 when the label is not a recognised clear, 1 for a 1CC, 3 for any other
/// clear/challenge term (NM, NB, NMNB...).
pub fn clear_tone(label: &str) -> i32 {
    let cleaned = clean_key(label);
    match canonical_term(&cleaned) {
        Some(CLEAR_LABEL) => 1,
        Some(_) => 3,
        None => 0,
    }
}

pub fn is_clear(label: &str) -> bool {
    clear_tone(label) != 0
}

/// `tone` used by the UI to colour a cell: 0 empty, 1 1CC, 2 custom note,
/// 3 another recognised clear term.
pub fn tone(label: &str) -> i32 {
    if label.trim().is_empty() {
        return 0;
    }
    match clear_tone(label) {
        0 => 2,
        other => other,
    }
}

/// Save layout: game key -> row name -> column -> label, plus the set of
/// games whose cards are folded shut in the tracker.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OneccSave {
    #[serde(default)]
    pub games: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
    #[serde(default)]
    pub collapsed: BTreeSet<String>,
    #[serde(default)]
    pub pinned: Option<CellRef>,
    #[serde(default)]
    pub dismissed: BTreeSet<CellRef>,
}

pub fn save_path() -> PathBuf {
    paths::config_dir().join("onecc.json")
}

/// Maximum number of automatic import backups kept for manual recovery.
const MAX_IMPORT_BACKUPS: usize = 20;
const IMPORT_BACKUP_PREFIX: &str = "onecc-";
/// Names the one backup that Undo last import may restore.
const IMPORT_BACKUP_MARKER: &str = "last_import.json";

fn import_backup_dir() -> PathBuf {
    paths::config_dir().join("onecc_backups")
}

fn is_import_backup_name(name: &str) -> bool {
    name.starts_with(IMPORT_BACKUP_PREFIX) && name.ends_with(".json")
}

fn list_import_backups(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(is_import_backup_name)
        })
        .collect();
    files.sort();
    files
}

/// Reads the undo marker and returns that backup only if it still exists.
fn active_import_backup_in(dir: &Path) -> Option<PathBuf> {
    let backup_name: String = util::read_json(&dir.join(IMPORT_BACKUP_MARKER))?;
    list_import_backups(dir)
        .into_iter()
        .find(|path| path.file_name().and_then(|name| name.to_str()) == Some(backup_name.as_str()))
}

pub fn has_import_backup() -> bool {
    active_import_backup_in(&import_backup_dir()).is_some()
}

fn unique_backup_path(dir: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%9f");
    for counter in 0u32.. {
        let path = dir.join(format!("{IMPORT_BACKUP_PREFIX}{stamp}-{counter:03}.json"));
        if !path.exists() {
            return path;
        }
    }
    unreachable!()
}

/// A backup made before an import, plus the undo point that was active before
/// the new backup replaced it.
pub struct ImportBackup {
    path: PathBuf,
    previous_marker: Option<String>,
}

impl ImportBackup {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Save a copy of the tracker before an import, keeping the newest backups.
/// The new backup becomes the only backup that Undo last import can restore.
pub fn create_import_backup(save: &OneccSave) -> std::io::Result<ImportBackup> {
    create_import_backup_in(&import_backup_dir(), save)
}

fn create_import_backup_in(dir: &Path, save: &OneccSave) -> std::io::Result<ImportBackup> {
    std::fs::create_dir_all(dir)?;
    let path = unique_backup_path(dir);
    util::write_json_atomic(&path, save)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| std::io::Error::other("invalid import backup file name"))?
        .to_string();
    let marker_path = dir.join(IMPORT_BACKUP_MARKER);
    let previous_marker: Option<String> = util::read_json(&marker_path);
    if let Err(e) = util::write_json_atomic(&marker_path, &file_name) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    let backups = list_import_backups(dir);
    let excess = backups.len().saturating_sub(MAX_IMPORT_BACKUPS);
    if excess > 0 {
        for old in backups.into_iter().filter(|old| old != &path).take(excess) {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(ImportBackup { path, previous_marker })
}

/// Remove a backup whose import changed nothing and make the earlier undo
/// point active again.
pub fn discard_import_backup(backup: &ImportBackup) {
    discard_import_backup_in(&import_backup_dir(), backup);
}

fn discard_import_backup_in(dir: &Path, backup: &ImportBackup) {
    let marker_path = dir.join(IMPORT_BACKUP_MARKER);
    let still_exists = backup.previous_marker.as_deref().is_some_and(|name| {
        list_import_backups(dir)
            .iter()
            .any(|path| path.file_name().and_then(|n| n.to_str()) == Some(name))
    });
    if still_exists {
        if let Some(name) = &backup.previous_marker {
            if let Err(e) = util::write_json_atomic(&marker_path, name) {
                eprintln!("could not restore import undo point: {e}");
            }
        }
    } else if let Err(e) = std::fs::remove_file(&marker_path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("could not clear import undo point: {e}");
        }
    }
    if let Err(e) = std::fs::remove_file(&backup.path) {
        eprintln!("could not remove unused import backup: {e}");
    }
}

/// Restore the backup from the latest import and clear the undo point so a
/// second click cannot restore an older backup.
pub fn restore_import_backup() -> Result<PathBuf, String> {
    restore_import_backup_in(&import_backup_dir(), &save_path())
}

fn restore_import_backup_in(dir: &Path, tracker: &Path) -> Result<PathBuf, String> {
    let backup = active_import_backup_in(dir)
        .ok_or_else(|| "No import backup was found.".to_string())?;
    let mut save: OneccSave = util::read_json(&backup)
        .ok_or_else(|| format!("The backup file could not be read: {}", backup.display()))?;
    save.sanitize();
    util::write_json_atomic(tracker, &save)
        .map_err(|e| format!("Could not restore the tracker backup: {e}"))?;
    // Remove the marker and the used backup. If either file is gone, Undo
    // stays disabled and older backups cannot be restored.
    if let Err(e) = std::fs::remove_file(dir.join(IMPORT_BACKUP_MARKER)) {
        eprintln!("could not clear import undo point: {e}");
    }
    if let Err(e) = std::fs::remove_file(&backup) {
        eprintln!("could not remove restored import backup: {e}");
    }
    Ok(backup)
}

impl OneccSave {
    pub fn load() -> Self {
        let mut save: Self = util::read_json(&save_path()).unwrap_or_default();
        save.sanitize();
        save
    }

    pub fn store(&self) -> std::io::Result<()> {
        util::write_json_atomic(&save_path(), self)
    }

    pub fn get(&self, game: &str, shot: &str, difficulty: &str) -> &str {
        self.games
            .get(game)
            .and_then(|shots| shots.get(shot))
            .and_then(|diffs| diffs.get(difficulty))
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn set(&mut self, game: &str, shot: &str, difficulty: &str, label: &str) {
        let Some(table) = table(game) else { return };
        if !table.shots.contains(&shot) || !table.difficulties.contains(&difficulty) {
            return;
        }
        let label = normalize_label(label);
        if label.is_empty() {
            self.remove(game, shot, difficulty);
            return;
        }
        self.games
            .entry(game.to_string())
            .or_default()
            .entry(shot.to_string())
            .or_default()
            .insert(difficulty.to_string(), label);
    }

    fn remove(&mut self, game: &str, shot: &str, difficulty: &str) {
        let Some(shots) = self.games.get_mut(game) else { return };
        if let Some(diffs) = shots.get_mut(shot) {
            diffs.remove(difficulty);
            if diffs.is_empty() {
                shots.remove(shot);
            }
        }
        if shots.is_empty() {
            self.games.remove(game);
        }
    }

    pub fn cleared_count(&self, game: &str) -> usize {
        self.games
            .get(game)
            .map(|shots| shots.values().flat_map(|diffs| diffs.values()).filter(|label| is_clear(label)).count())
            .unwrap_or(0)
    }

    /// How many cells use each recognised clear term, in `clear_terms` order.
    pub fn term_counts(&self) -> Vec<(&'static str, usize)> {
        self.term_counts_filtered(|_| true)
    }

    /// Clear-term counts with hidden games left out.
    pub fn term_counts_excluding(&self, hidden: &BTreeSet<String>) -> Vec<(&'static str, usize)> {
        self.term_counts_filtered(|key| !hidden.contains(key))
    }

    fn term_counts_filtered(&self, keep: impl Fn(&str) -> bool) -> Vec<(&'static str, usize)> {
        let mut counts = vec![0usize; CLEAR_TERMS.len()];
        for (game, shots) in self.games.iter().filter(|(game, _)| keep(game)) {
            let _ = game;
            for diffs in shots.values() {
                for label in diffs.values() {
                    let cleaned = clean_key(label);
                    if let Some(canon) = canonical_term(&cleaned) {
                        if let Some(i) = CLEAR_TERMS.iter().position(|(name, _)| *name == canon) {
                            counts[i] += 1;
                        }
                    }
                }
            }
        }
        CLEAR_TERMS.iter().zip(counts).map(|((name, _), count)| (*name, count)).collect()
    }

    /// Cells that hold free-form notes rather than a recognised clear term.
    pub fn note_count(&self) -> usize {
        self.note_count_filtered(|_| true)
    }

    /// Custom-note count with hidden games left out.
    pub fn note_count_excluding(&self, hidden: &BTreeSet<String>) -> usize {
        self.note_count_filtered(|key| !hidden.contains(key))
    }

    fn note_count_filtered(&self, keep: impl Fn(&str) -> bool) -> usize {
        self.games
            .iter()
            .filter(|(game, _)| keep(game))
            .flat_map(|(_, shots)| shots.values())
            .flat_map(|diffs| diffs.values())
            .filter(|label| !label.trim().is_empty() && !is_clear(label))
            .count()
    }

    /// Drop anything that does not match the catalog, so hand-edited files
    /// with typos do not leak stale entries back into the save.
    fn sanitize(&mut self) {
        // Old character-level rows become the main-season / first spirit row
        // so existing tracker entries survive the split into shot types.
        const LEGACY: &[(&str, &[(&str, &str)])] = &[
            (
                "th16",
                &[
                    ("Reimu", "Reimu Spring"),
                    ("Marisa", "Marisa Winter"),
                    ("Cirno", "Cirno Summer"),
                    ("Aya", "Aya Autumn"),
                ],
            ),
            (
                "th17",
                &[("Reimu", "Reimu Wolf"), ("Marisa", "Marisa Wolf"), ("Youmu", "Youmu Wolf")],
            ),
        ];
        for (game, maps) in LEGACY {
            let Some(shots) = self.games.get_mut(*game) else { continue };
            for (old, new) in *maps {
                if let Some(diffs) = shots.remove(*old) {
                    let target = shots.entry((*new).to_string()).or_default();
                    for (difficulty, label) in diffs {
                        target.entry(difficulty).or_insert(label);
                    }
                }
            }
        }
        self.games.retain(|game_key, shots| {
            let Some(table) = table(game_key) else { return false };
            shots.retain(|shot, diffs| {
                if !table.shots.contains(&shot.as_str()) {
                    return false;
                }
                diffs.retain(|difficulty, label| {
                    if !table.difficulties.contains(&difficulty.as_str()) {
                        return false;
                    }
                    *label = normalize_label(label);
                    !label.is_empty()
                });
                !diffs.is_empty()
            });
            !shots.is_empty()
        });
        // TH16 Extra has one cell per character. Move old Extra entries from
        // the four seasonal rows onto the first row of the character group.
        if let Some(shots) = self.games.get_mut("th16") {
            for chunk in TH16_SHOTS.chunks(TH16_EXTRA_SPAN) {
                let primary = chunk[0];
                let mut moved = Vec::new();
                for &shot in &chunk[1..] {
                    if let Some(diffs) = shots.get_mut(shot) {
                        if let Some(label) = diffs.remove("Extra") {
                            moved.push(label);
                        }
                    }
                }
                shots.retain(|_, diffs| !diffs.is_empty());
                if moved.is_empty() {
                    continue;
                }
                let target = shots.entry(primary.to_string()).or_default();
                let existing = target.get("Extra").cloned();
                let existing_clear = existing.as_deref().is_some_and(is_clear);
                if existing.is_none() || (!existing_clear && moved.iter().any(|l| is_clear(l))) {
                    if let Some(label) = moved.iter().find(|l| is_clear(l)).or_else(|| moved.first()) {
                        target.insert("Extra".to_string(), label.clone());
                    }
                }
            }
        }
        self.collapsed.retain(|key| table(key).is_some());
        let valid = |cell: &CellRef| {
            table(&cell.key).is_some_and(|t| {
                t.shots.contains(&cell.shot.as_str()) && t.difficulties.contains(&cell.difficulty.as_str())
            })
        };
        if let Some(cell) = &mut self.pinned {
            if cell.difficulty == "Extra" {
                if let Some(primary) = extra_primary_shot(&cell.key, &cell.shot) {
                    cell.shot = primary.to_string();
                }
            }
        }
        if self.pinned.as_ref().is_some_and(|cell| !valid(cell)) {
            self.pinned = None;
        }
        let dismissed = std::mem::take(&mut self.dismissed);
        self.dismissed = dismissed
            .into_iter()
            .filter(|cell| {
                if cell.difficulty == "Extra" && extra_span(table(&cell.key).unwrap_or(&TABLES[0])) > 1 {
                    if extra_primary_shot(&cell.key, &cell.shot) != Some(cell.shot.as_str()) {
                        return false;
                    }
                }
                valid(cell) && self.get(&cell.key, &cell.shot, &cell.difficulty).trim().is_empty()
            })
            .collect();
    }
}

/// Build a plain-text export of the clear cells in the selected games.
/// Returns the text and the number of clears written.
pub fn export_clears_text(save: &OneccSave, keys: &BTreeSet<String>) -> (String, usize) {
    let mut out = String::from("Mukyu Launcher clear tracker export\n");
    out.push_str("====================================\n");
    let mut total = 0usize;
    for table in TABLES {
        if !keys.contains(table.key) {
            continue;
        }
        let mut lines = Vec::new();
        for shot in table.shots {
            for difficulty in table.difficulties {
                let label = save.get(table.key, shot, difficulty);
                if is_clear(label) {
                    lines.push(format!("  {shot} - {difficulty}: {label}\n"));
                }
            }
        }
        if lines.is_empty() {
            continue;
        }
        out.push('\n');
        let noun = if lines.len() == 1 { "clear" } else { "clears" };
        out.push_str(&format!("{} ({}) - {} {noun}\n", title(table.key), table.key, lines.len()));
        for line in &lines {
            out.push_str(line);
        }
        total += lines.len();
    }
    if total == 0 {
        out.push_str("\nNo clear cells in the selected games.\n");
    }
    (out, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_game_has_a_title() {
        for t in TABLES {
            assert_ne!(title(t.key), t.key, "missing title for {}", t.key);
        }
        assert_eq!(title("th6"), "Touhou 6: The Embodiment of Scarlet Devil");
    }

    #[test]
    fn free_text_labels_are_normalized_and_kept() {
        assert_eq!(normalize_label("  1cc "), "1CC");
        assert_eq!(normalize_label("Boss 6"), "Boss 6");
        assert_eq!(normalize_label("   "), "");
        assert_eq!(normalize_label(&"x".repeat(80)).chars().count(), MAX_LABEL_CHARS);
        assert_eq!(tone(""), 0);
        assert_eq!(tone("1CC"), 1);
        assert_eq!(tone("1cc"), 1);
        assert_eq!(tone("No Miss"), 3);
        assert_eq!(tone("custom text"), 2);
    }

    #[test]
    fn shmup_clear_terms_light_up_and_count_as_clears() {
        assert_eq!(normalize_label("nm"), "NM");
        assert_eq!(normalize_label("No Miss"), "NM");
        assert_eq!(normalize_label("  no   bomb "), "NB");
        assert_eq!(normalize_label("no miss no bomb"), "NMNB");
        assert_eq!(normalize_label("nn"), "NN");
        assert_eq!(normalize_label("NN"), "NN");
        assert_eq!(normalize_label("NM/NB"), "NMNB");
        assert_eq!(normalize_label("nnn"), "NNN");
        assert_eq!(normalize_label("1lc"), "NM");
        assert_eq!(normalize_label("one life clear"), "NM");
        // Removed terms are plain custom notes now.
        assert_eq!(normalize_label("no focus"), "no focus");
        assert_eq!(normalize_label("no vertical"), "no vertical");
        assert_eq!(normalize_label("no-death"), "no-death");
        assert_eq!(normalize_label("no shooting"), "no shooting");
        assert_eq!(normalize_label("no items"), "no items");
        for label in ["1CC", "NM", "NB", "NMNB", "NN", "NNN"] {
            assert!(is_clear(label), "{label} should be a clear");
        }
        for label in ["NF", "NV", "No Death", "Pacifist", "No Items", "no focus", "no items"] {
            assert!(!is_clear(label), "{label} should not be a clear");
        }
        for removed in ["NF", "NV", "No Death", "Pacifist", "No Items"] {
            assert!(!CLEAR_TERMS.iter().any(|(name, _)| *name == removed));
        }
        assert!(!CLEAR_TERMS.iter().any(|(name, _)| *name == "1LC"));
        assert_eq!(tone("NM"), 3);
        assert_eq!(tone("NMNB"), 3);
        assert_eq!(tone("NN"), 3);
        assert_eq!(tone("Boss 6"), 2);
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "no miss");
        assert_eq!(save.get("th6", "Reimu A", "Normal"), "NM");
        assert_eq!(save.cleared_count("th6"), 1);

        save.set("th6", "Reimu A", "Hard", "nn");
        save.set("th6", "Reimu A", "Lunatic", "1cc");
        save.set("th6", "Reimu B", "Easy", "Boss 6");
        let counts: BTreeMap<_, _> = save.term_counts().into_iter().collect();
        assert_eq!(counts["1CC"], 1);
        assert_eq!(counts["NM"], 1);
        assert_eq!(counts["NN"], 1);
        assert_eq!(counts["NMNB"], 0);
        assert_eq!(counts["NB"], 0);
        assert_eq!(save.note_count(), 1);
    }

    #[test]
    fn set_accepts_any_text_and_clear_removes_it() {
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "Boss 6");
        assert_eq!(save.get("th6", "Reimu A", "Normal"), "Boss 6");
        assert_eq!(save.cleared_count("th6"), 0);
        save.set("th6", "Reimu A", "Normal", "1cc");
        assert_eq!(save.get("th6", "Reimu A", "Normal"), "1CC");
        assert_eq!(save.cleared_count("th6"), 1);
        save.set("th6", "Reimu A", "Normal", "");
        assert!(save.games.is_empty());
        save.set("th6", "Nobody", "Normal", "1CC");
        save.set("th6", "Reimu A", "Nope", "1CC");
        assert!(save.games.is_empty());
    }

    #[test]
    fn hand_edited_entries_are_sanitized() {
        let mut save: OneccSave = serde_json::from_str(
            r#"{"games":{"th6":{"Reimu A":{"Normal":"1CC","Nope":"1CC"},"Nobody":{"Hard":"1CC"}},"th99":{"X":{"Easy":"1CC"}}},"collapsed":["th6","th99"]}"#,
        )
        .unwrap();
        save.sanitize();
        assert_eq!(save.get("th6", "Reimu A", "Normal"), "1CC");
        assert_eq!(save.get("th6", "Reimu A", "Nope"), "");
        assert_eq!(save.get("th6", "Nobody", "Hard"), "");
        assert!(save.games.get("th99").is_none());
        assert!(save.collapsed.contains("th6"));
        assert!(!save.collapsed.contains("th99"));
    }

    #[test]
    fn tables_cover_requested_rosters() {
        for key in ["th9", "th13"] {
            let t = table(key).unwrap();
            assert!(t.difficulties.contains(&"Extra"), "{key} needs Extra");
        }
        let th15 = table("th15").unwrap();
        assert!(th15.shots.contains(&"Reimu Pointdevice"));
        assert!(th15.shots.contains(&"Reimu Legacy"));
        assert!(th15.shots.contains(&"Reisen Legacy"));
        assert_eq!(th15.shots.len(), 8);
        let th16 = table("th16").unwrap();
        assert_eq!(th16.shots.len(), 16);
        assert!(th16.shots.contains(&"Reimu Winter"));
        assert!(th16.shots.contains(&"Marisa Winter"));
        assert!(th16.shots.contains(&"Cirno Spring"));
        assert!(th16.shots.contains(&"Aya Autumn"));
        let th17 = table("th17").unwrap();
        assert_eq!(th17.shots.len(), 9);
        assert!(th17.shots.contains(&"Marisa Wolf"));
        assert!(th17.shots.contains(&"Reimu Otter"));
        assert!(th17.shots.contains(&"Youmu Eagle"));
        let th20 = table("th20").unwrap();
        assert_eq!(th20.shots.len(), 16);
        assert!(th20.shots.contains(&"Reimu Scarlet Devil"));
        assert!(th20.shots.contains(&"Marisa Beast Hardiness"));
    }

    #[test]
    fn tables_cover_every_built_in_game_except_new_classic() {
        for g in games::GAMES {
            if g.key == "th6nc" {
                assert!(table(g.key).is_none());
            } else {
                assert!(table(g.key).is_some(), "missing table for {}", g.key);
            }
        }
    }

    #[test]
    fn new_tables_have_expected_rows_and_columns() {
        let fighting = ["th7.5", "th10.5", "th12.3", "th13.5", "th14.5", "th15.5", "th17.5"];
        for key in fighting {
            let t = table(key).unwrap();
            assert_eq!(t.row_label, ROW_CHAR, "{key} should label rows as characters");
            assert_eq!(t.difficulties, NO_EXTRA, "{key} should have four difficulties");
            assert!(!t.shots.is_empty());
        }
        assert_eq!(table("th12.3").unwrap().shots.len(), 20);
        assert_eq!(table("th15.5").unwrap().shots.len(), 19);
        assert_eq!(table("th17.5").unwrap().shots.len(), 7);
        let gfw = table("th12.8").unwrap();
        assert_eq!(gfw.row_label, ROW_ROUTE);
        assert_eq!(gfw.difficulties, STANDARD);
        assert_eq!(gfw.shots.len(), 6);
        assert_eq!(table("th12.5").unwrap().shots, &["Aya", "Hatate"]);
        assert_eq!(table("th12.5").unwrap().difficulties.len(), 14);
        assert_eq!(table("th9.5").unwrap().difficulties.len(), 11);
        assert_eq!(table("th14.3").unwrap().difficulties.len(), 10);
        assert_eq!(table("th16.5").unwrap().difficulties, &["Normal Week", "Wrong Week", "Nightmare Week", "Diary"]);
        assert_eq!(table("th18.5").unwrap().difficulties.len(), 9);
        assert_eq!(table("th3").unwrap().shots.len(), 9);
        assert_eq!(table("th1").unwrap().difficulties, NO_EXTRA);
        assert!(table("th2").unwrap().difficulties.contains(&"Extra"));
        assert_eq!(table("th3").unwrap().difficulties, NO_EXTRA);
        assert!(table("th4").unwrap().difficulties.contains(&"Extra"));
        assert!(table("th5").unwrap().difficulties.contains(&"Extra"));
    }

    fn suggest(save: &OneccSave, limit: usize) -> Vec<NextClear> {
        next_clears(save, &BTreeSet::new(), limit)
    }

    #[test]
    fn legacy_character_rows_move_to_split_shot_types() {
        let mut save: OneccSave = serde_json::from_str(
            r#"{"games":{"th16":{"Reimu":{"Hard":"1CC"}},"th17":{"Marisa":{"Normal":"NM"}}}}"#,
        )
        .unwrap();
        save.sanitize();
        assert_eq!(save.get("th16", "Reimu Spring", "Hard"), "1CC");
        assert_eq!(save.get("th17", "Marisa Wolf", "Normal"), "NM");
    }

    #[test]
    fn next_clear_prefers_a_gap_between_same_difficulty_clears() {
        let mut save = OneccSave::default();
        save.set("th7", "Reimu A", "Hard", "1CC");
        save.set("th11", "Reimu A", "Hard", "1CC");
        let list = suggest(&save, 3);
        assert!(list.len() <= 3);
        assert_eq!(list[0].key, "th10");
        assert_eq!(list[0].shot, "Reimu A");
        assert_eq!(list[0].difficulty, "Hard");
        // The next difficulty on the cleared games is also offered.
        assert!(list.iter().any(|s| s.key == "th7" && s.difficulty == "Lunatic"));
        assert!(list.iter().any(|s| s.key == "th11" && s.difficulty == "Lunatic"));
    }

    #[test]
    fn next_clear_suggests_the_next_difficulty_on_the_same_row() {
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "1CC");
        let list = suggest(&save, 3);
        assert_eq!(list[0].key, "th6");
        assert_eq!(list[0].shot, "Reimu A");
        assert_eq!(list[0].difficulty, "Hard");
        assert!(list.len() <= 3);
    }

    #[test]
    fn next_clear_ignores_notes_and_filled_cells() {
        let mut notes = OneccSave::default();
        notes.set("th6", "Reimu A", "Normal", "Boss 6");
        assert!(suggest(&notes, 3).is_empty());

        let mut save = OneccSave::default();
        save.set("th7", "Reimu A", "Hard", "1CC");
        save.set("th11", "Reimu A", "Hard", "1CC");
        save.set("th10", "Reimu A", "Hard", "Boss note");
        let list = suggest(&save, 3);
        assert!(!list.iter().any(|s| s.key == "th10" && s.shot == "Reimu A" && s.difficulty == "Hard"));
    }

    #[test]
    fn next_clear_skips_hidden_games_and_keeps_the_limit() {
        let mut save = OneccSave::default();
        save.set("th7", "Reimu A", "Hard", "1CC");
        save.set("th11", "Reimu A", "Hard", "1CC");
        save.set("th10", "Reimu A", "Hard", "1CC");
        let mut hidden = BTreeSet::new();
        hidden.insert("th10".to_string());
        let list = next_clears(&save, &hidden, 2);
        assert!(list.len() <= 2);
        assert!(list.iter().all(|s| s.key != "th10"));

        let full = suggest(&save, 2);
        assert_eq!(full.len(), 2);
        assert_ne!(full[0].key, full[1].key);
    }

    #[test]
    fn th16_extra_is_one_merged_cell_per_character() {
        let t = table("th16").unwrap();
        assert_eq!(extra_span(t), 4);
        assert_eq!(cell_count(t), 68);
        let mut save = OneccSave::default();
        save.set("th16", "Marisa Winter", "Extra", "1CC");
        save.set("th16", "Marisa Winter", "Hard", "NM");
        save.set("th16", "Reimu Spring", "Extra", "note");
        save.set("th16", "Reimu Summer", "Extra", "1CC");
        save.pinned = Some(CellRef::new("th16", "Marisa Winter", "Extra"));
        save.dismissed.insert(CellRef::new("th16", "Cirno Summer", "Extra"));
        save.sanitize();
        assert_eq!(save.get("th16", "Marisa Spring", "Extra"), "1CC");
        assert_eq!(save.get("th16", "Marisa Winter", "Extra"), "");
        assert_eq!(save.get("th16", "Marisa Winter", "Hard"), "NM");
        assert_eq!(save.get("th16", "Reimu Spring", "Extra"), "1CC");
        assert_eq!(save.get("th16", "Reimu Summer", "Extra"), "");
        assert_eq!(save.pinned.as_ref().unwrap().shot, "Marisa Spring");
        assert!(save.dismissed.is_empty());
    }

    #[test]
    fn next_clear_can_filter_and_hide_suggestions() {
        let mut save = OneccSave::default();
        save.set("th7", "Reimu A", "Hard", "1CC");
        save.set("th11", "Reimu A", "Hard", "1CC");
        let hidden = BTreeSet::new();
        let hard = next_clears_filtered(&save, &hidden, 3, Some("Hard"), &BTreeSet::new());
        assert!(!hard.is_empty());
        assert!(hard.iter().all(|s| s.difficulty == "Hard"));
        assert_eq!(hard[0].key, "th10");
        let mut dismissed = BTreeSet::new();
        dismissed.insert(CellRef::new("th10", "Reimu A", "Hard"));
        let list = next_clears_filtered(&save, &hidden, 3, Some("Hard"), &dismissed);
        assert!(list.iter().all(|s| !(s.key == "th10" && s.shot == "Reimu A" && s.difficulty == "Hard")));
    }

    #[test]
    fn exports_only_selected_clear_cells() {
        let mut save = OneccSave::default();
        save.set("th7", "Reimu A", "Normal", "1CC");
        save.set("th7", "Reimu B", "Hard", "NM");
        save.set("th7", "Marisa A", "Easy", "Boss note");
        save.set("th10", "Reimu A", "Normal", "1CC");
        let keys: BTreeSet<String> = ["th7".to_string()].into_iter().collect();
        let (text, count) = export_clears_text(&save, &keys);
        assert_eq!(count, 2);
        assert!(text.contains("Touhou 7: Perfect Cherry Blossom (th7) - 2 clears"));
        assert!(text.contains("  Reimu A - Normal: 1CC\n"));
        assert!(text.contains("  Reimu B - Hard: NM\n"));
        assert!(!text.contains("Boss note"));
        assert!(!text.contains("Touhou 10"));
    }

    #[test]
    fn pinned_and_dismissed_hand_edits_are_sanitized() {
        let mut save: OneccSave = serde_json::from_str(
            r#"{"pinned":{"key":"th6","shot":"Reimu A","difficulty":"Normal"},"dismissed":[{"key":"th6","shot":"Reimu B","difficulty":"Easy"},{"key":"th6","shot":"Nobody","difficulty":"Easy"}]}"#,
        )
        .unwrap();
        save.sanitize();
        assert!(save.pinned.is_some());
        assert_eq!(save.dismissed.len(), 1);
        save.set("th6", "Reimu B", "Easy", "1CC");
        save.sanitize();
        assert!(save.dismissed.is_empty());
    }

    #[test]
    fn hidden_games_are_left_out_of_term_counts() {
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "1CC");
        save.set("th3", "Reimu", "Normal", "NM");
        let hidden: BTreeSet<String> = ["th3".to_string()].into_iter().collect();
        let counts: BTreeMap<_, _> = save.term_counts_excluding(&hidden).into_iter().collect();
        assert_eq!(counts["1CC"], 1);
        assert_eq!(counts["NM"], 0);
        assert_eq!(save.note_count(), 0);
    }

    fn temp_backup_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mukyu-onecc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn import_backups_are_timestamped_and_keep_the_newest_twenty() {
        let root = temp_backup_dir("backup-prune");
        let backup_dir = root.join("onecc_backups");
        let last_index = MAX_IMPORT_BACKUPS + 2;
        for i in 0..=last_index {
            let mut save = OneccSave::default();
            save.set("th6", "Reimu A", "Normal", &format!("Boss {i}"));
            create_import_backup_in(&backup_dir, &save).unwrap();
        }
        let backups = list_import_backups(&backup_dir);
        assert_eq!(backups.len(), MAX_IMPORT_BACKUPS);
        assert!(backups.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(active_import_backup_in(&backup_dir), backups.last().cloned());
        let newest: OneccSave = util::read_json(backups.last().unwrap()).unwrap();
        assert_eq!(newest.get("th6", "Reimu A", "Normal"), format!("Boss {last_index}"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_restores_newest_backup_and_blocks_a_second_click() {
        let root = temp_backup_dir("backup-undo");
        let backup_dir = root.join("onecc_backups");
        let tracker = root.join("onecc.json");

        let mut before_first = OneccSave::default();
        before_first.set("th6", "Reimu A", "Normal", "1CC");
        create_import_backup_in(&backup_dir, &before_first).unwrap();

        let mut before_second = before_first.clone();
        before_second.set("th6", "Reimu B", "Hard", "Boss note");
        create_import_backup_in(&backup_dir, &before_second).unwrap();

        let mut imported = before_second.clone();
        imported.set("th10", "Reimu A", "Lunatic", "1CC");
        util::write_json_atomic(&tracker, &imported).unwrap();

        let restored = restore_import_backup_in(&backup_dir, &tracker).unwrap();
        assert!(!restored.exists());
        assert!(active_import_backup_in(&backup_dir).is_none());
        assert_eq!(list_import_backups(&backup_dir).len(), 1);
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th6", "Reimu A", "Normal"), "1CC");
        assert_eq!(loaded.get("th6", "Reimu B", "Hard"), "Boss note");
        assert_eq!(loaded.get("th10", "Reimu A", "Lunatic"), "");

        // Manual edits after Undo must survive a second click, and the older
        // backup must stay untouched on disk.
        let mut edited = loaded;
        edited.set("th6", "Marisa A", "Easy", "Manual note");
        util::write_json_atomic(&tracker, &edited).unwrap();
        assert!(restore_import_backup_in(&backup_dir, &tracker).is_err());
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th6", "Marisa A", "Easy"), "Manual note");
        assert_eq!(loaded.get("th6", "Reimu B", "Hard"), "Boss note");
        assert_eq!(list_import_backups(&backup_dir).len(), 1);

        // A new import creates a new single undo point.
        create_import_backup_in(&backup_dir, &loaded).unwrap();
        assert_eq!(list_import_backups(&backup_dir).len(), 2);
        util::write_json_atomic(&tracker, &imported).unwrap();
        restore_import_backup_in(&backup_dir, &tracker).unwrap();
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th6", "Marisa A", "Easy"), "Manual note");
        assert_eq!(loaded.get("th10", "Reimu A", "Lunatic"), "");
        assert!(active_import_backup_in(&backup_dir).is_none());
        assert_eq!(list_import_backups(&backup_dir).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn older_backups_are_not_undoable_without_the_marker() {
        let root = temp_backup_dir("backup-marker");
        let backup_dir = root.join("onecc_backups");
        let tracker = root.join("onecc.json");
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "1CC");
        create_import_backup_in(&backup_dir, &save).unwrap();
        let marker = backup_dir.join(IMPORT_BACKUP_MARKER);

        std::fs::remove_file(&marker).unwrap();
        assert_eq!(list_import_backups(&backup_dir).len(), 1);
        assert!(active_import_backup_in(&backup_dir).is_none());
        assert!(restore_import_backup_in(&backup_dir, &tracker).is_err());

        util::write_json_atomic(&marker, &"../onecc-other.json").unwrap();
        assert!(active_import_backup_in(&backup_dir).is_none());
        assert!(restore_import_backup_in(&backup_dir, &tracker).is_err());
        assert_eq!(list_import_backups(&backup_dir).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_restore_keeps_the_undo_point_and_tracker() {
        let root = temp_backup_dir("backup-failed-restore");
        let backup_dir = root.join("onecc_backups");
        let tracker = root.join("onecc.json");
        let mut save = OneccSave::default();
        save.set("th6", "Reimu A", "Normal", "1CC");
        create_import_backup_in(&backup_dir, &save).unwrap();
        let backup = active_import_backup_in(&backup_dir).unwrap();
        std::fs::write(&backup, b"not json").unwrap();
        let mut current = save.clone();
        current.set("th10", "Reimu A", "Normal", "1CC");
        util::write_json_atomic(&tracker, &current).unwrap();

        assert!(restore_import_backup_in(&backup_dir, &tracker).is_err());
        assert_eq!(active_import_backup_in(&backup_dir), Some(backup.clone()));
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th10", "Reimu A", "Normal"), "1CC");

        util::write_json_atomic(&backup, &save).unwrap();
        restore_import_backup_in(&backup_dir, &tracker).unwrap();
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th10", "Reimu A", "Normal"), "");
        assert!(active_import_backup_in(&backup_dir).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discarding_a_backup_restores_the_previous_undo_point() {
        let root = temp_backup_dir("backup-discard");
        let backup_dir = root.join("onecc_backups");
        let tracker = root.join("onecc.json");
        let mut first = OneccSave::default();
        first.set("th6", "Reimu A", "Normal", "1CC");
        let first_backup = create_import_backup_in(&backup_dir, &first).unwrap();
        let mut second = first.clone();
        second.set("th6", "Reimu B", "Normal", "NM");
        let failed_backup = create_import_backup_in(&backup_dir, &second).unwrap();

        // A failed import discards its backup and keeps the first undo point.
        discard_import_backup_in(&backup_dir, &failed_backup);
        assert!(!failed_backup.path().exists());
        assert_eq!(active_import_backup_in(&backup_dir), Some(first_backup.path().to_path_buf()));
        util::write_json_atomic(&tracker, &second).unwrap();
        restore_import_backup_in(&backup_dir, &tracker).unwrap();
        let loaded: OneccSave = util::read_json(&tracker).unwrap();
        assert_eq!(loaded.get("th6", "Reimu A", "Normal"), "1CC");
        assert_eq!(loaded.get("th6", "Reimu B", "Normal"), "");

        // Without an earlier undo point, discard leaves Undo disabled.
        let failed_backup = create_import_backup_in(&backup_dir, &first).unwrap();
        discard_import_backup_in(&backup_dir, &failed_backup);
        assert!(active_import_backup_in(&backup_dir).is_none());
        assert_eq!(list_import_backups(&backup_dir).len(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
