//! Import clears from Touhou score files (`scorethXX.dat` / `score.dat`, TH6–TH20).
//!
//! Container decryption (ThCrypt), LZSS decompression and chapter framing follow
//! the BSD-2-Clause `ThScoreFileConverter` reference implementation by
//! IIHOSHI Yoshinori (https://github.com/y-iihoshi/ThScoreFileConverter).
//!
//! Score files do not record lives or bombs used. Main-game one-credit full
//! clears are imported as `1CC`, and existing tracker entries are never
//! overwritten. For TH7-TH18 this uses the stage progress and continue count of
//! each high-score entry. TH20 keeps per-profile stage-clear counters (including
//! and excluding continued runs) that are not limited to the top ten scores;
//! those are used instead because a TH20 main clear can share stage value 6 with
//! a final-stage game over. TH6 has no continue count, and TH9 stores clear
//! counters per character and difficulty, and TH18.5 stores per-stage clear
//! flags, so those import recorded clears as `1CC`.
//!
//! Photo spinoffs (TH9.5, TH12.5, TH12.8, TH14.3 and TH16.5) keep per-scene or
//! per-route clear data. TH16.5 is tracked by week, so a week is marked only when
//! every scene of all its days is cleared.

use std::collections::BTreeSet;
use std::path::Path;

use crate::onecc::{self, OneccSave};

const THCRYPT_KEY: u8 = 0xAC;
const THCRYPT_STEP: u8 = 0x35;
const THCRYPT_BLOCK: usize = 0x10;
const MAX_DECODED: usize = 64 * 1024 * 1024;

/// Where a score file keeps its clear data.
#[derive(Clone, Copy)]
enum ImportLayout {
    /// High-score tables: 10 records per difficulty, per game mode.
    Rankings {
        record_size: usize,
        levels: usize,
        /// Ranking table offsets for each game mode (TH15 has two modes).
        bases: &'static [usize],
    },
    /// TH20 profiles keep per-difficulty clear counters instead.
    Th20Counters,
    /// TH9.5 per-scene chapters (level = number / 10, scene = number % 10 + 1).
    Th095Scenes,
    /// TH12.5 per-scene chapters, one row per character.
    Th125Scenes,
    /// TH12.8 per-route chapters with clear counts per difficulty.
    Th128Routes,
    /// TH14.3 per-scene chapters (Number is 1-based in SpellCards order).
    Th143Scenes,
    /// TH16.5 per-scene chapters (Number is 0-based in SpellCards order).
    Th165Weeks,
    /// TH18.5 CR chapters keep per-stage clear flags in a fixed tail array.
    Th185Stages,
}

struct GameSpec {
    key: &'static str,
    signature: &'static [u8; 4],
    layout: ImportLayout,
}

// Ranking record offsets shared by TH10-TH18 (28/32-byte records keep them).
const STAGE_OFFSET: usize = 4;
const CONTINUE_OFFSET: usize = 5;
const DATE_OFFSET: usize = 16;
// TH16 appends the sub-season (Spring, Summer, Autumn, Winter, Extra) to the
// 32-byte record.
const TH16_SEASON_OFFSET: usize = 28;
// Main clears store stage 8 (Clear); Extra clears store 8 or 9 (ExtraClear).
const CLEAR_STAGE: u8 = 8;
const CLASSIC_BASES: &[usize] = &[4];
const TH15_BASES: &[usize] = &[4, 20876];

// TH20 profile data starts after the 12-byte record header. Its statistics
// block (record offset 0x76B0) has two arrays of seven i32 counters: stage
// clears including continues, then stage clears with no continue. The first
// five entries are Easy, Normal, Hard, Lunatic and Extra.
const TH20_CLEARS_OFFSET: usize = 0x76B0 - 0x0C + 8;
const TH20_NO_CONTINUE_OFFSET: usize = TH20_CLEARS_OFFSET + 7 * 4;

// TH18.5 CR chapters store one 8-byte record per wave difficulty and stage:
// best score (i32), a zero byte, then a clear flag at +5. Record index is
// difficulty * 11 + stage definition index; stage definitions 1..9 map to
// BM_LEVELS 0..8, and definition 0 is unused.
const TH185_RECORD_BASE: usize = 0x12EE4;
const TH185_GROUPS: usize = 7;
const TH185_SCENE_SLOTS: usize = 11;
const TH185_CLEAR_OFFSET: usize = 5;
const TH185_LEVELS: usize = 9;

const SPECS: &[GameSpec] = &[
    GameSpec { key: "th9.5", signature: b"TH95", layout: ImportLayout::Th095Scenes },
    GameSpec { key: "th10", signature: b"TH10", layout: ImportLayout::Rankings { record_size: 24, levels: 5, bases: CLASSIC_BASES } },
    GameSpec { key: "th11", signature: b"TH11", layout: ImportLayout::Rankings { record_size: 28, levels: 5, bases: CLASSIC_BASES } },
    GameSpec { key: "th12", signature: b"TH21", layout: ImportLayout::Rankings { record_size: 28, levels: 5, bases: CLASSIC_BASES } },
    GameSpec { key: "th12.5", signature: b"T125", layout: ImportLayout::Th125Scenes },
    GameSpec { key: "th12.8", signature: b"T821", layout: ImportLayout::Th128Routes },
    GameSpec { key: "th13", signature: b"TH31", layout: ImportLayout::Rankings { record_size: 28, levels: 7, bases: CLASSIC_BASES } },
    GameSpec { key: "th14", signature: b"TH41", layout: ImportLayout::Rankings { record_size: 28, levels: 7, bases: CLASSIC_BASES } },
    GameSpec { key: "th14.3", signature: b"T341", layout: ImportLayout::Th143Scenes },
    GameSpec { key: "th15", signature: b"TH51", layout: ImportLayout::Rankings { record_size: 32, levels: 7, bases: TH15_BASES } },
    GameSpec { key: "th16", signature: b"TH61", layout: ImportLayout::Rankings { record_size: 32, levels: 7, bases: CLASSIC_BASES } },
    GameSpec { key: "th16.5", signature: b"T561", layout: ImportLayout::Th165Weeks },
    GameSpec { key: "th17", signature: b"TH71", layout: ImportLayout::Rankings { record_size: 32, levels: 7, bases: CLASSIC_BASES } },
    GameSpec { key: "th18", signature: b"TH81", layout: ImportLayout::Rankings { record_size: 32, levels: 7, bases: CLASSIC_BASES } },
    GameSpec { key: "th18.5", signature: b"581T", layout: ImportLayout::Th185Stages },
    GameSpec { key: "th20", signature: b"TH02", layout: ImportLayout::Th20Counters },
];

/// Summary shown to the user after a score file has been imported.
#[derive(Clone, Debug, Default)]
pub struct ImportSummary {
    pub game_key: String,
    pub title: String,
    pub new_clears: usize,
    pub already_marked: usize,
    pub notes_kept: usize,
    pub continued_skipped: usize,
    pub scene_based: bool,
}

impl ImportSummary {
    pub fn message(&self) -> String {
        let mut lines = vec![format!("Imported {} ({})", self.title, self.game_key)];
        lines.push(format!("New 1CC clears: {}", self.new_clears));
        if self.already_marked > 0 {
            lines.push(format!("Already marked: {}", self.already_marked));
        }
        if self.notes_kept > 0 {
            lines.push(format!("Custom notes kept: {}", self.notes_kept));
        }
        if self.continued_skipped > 0 {
            lines.push(format!("Skipped (continued run): {}", self.continued_skipped));
        }
        lines.push(String::new());
        if self.scene_based {
            lines.push(
                "Photo spinoff cells are marked as 1CC only when every scene in that level, \
                 day, route or week is cleared. Existing tracker entries were left untouched."
                    .to_string(),
            );
        } else {
            lines.push(
                "Score files do not store lives or bombs used, so only one-credit full clears are \
                 imported (as 1CC). Existing tracker entries were left untouched."
                    .to_string(),
            );
        }
        lines.join("\n")
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    current: u8,
    mask: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, current: 0, mask: 0x80 }
    }

    fn read(&mut self, num: u32) -> u32 {
        let mut value = 0u32;
        for _ in 0..num {
            if self.mask == 0x80 {
                self.current = self.data.get(self.pos).copied().unwrap_or(0);
                self.pos += 1;
            }
            value <<= 1;
            if self.current & self.mask != 0 {
                value |= 1;
            }
            self.mask >>= 1;
            if self.mask == 0 {
                self.mask = 0x80;
            }
        }
        value
    }
}

/// ThCrypt block decryption (key 0xAC, step 0x35, block 0x10 for score files).
fn decrypt(data: &[u8], size: usize, key: u8, step: u8, mut block: usize, limit: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size);
    let mut key = key;
    let mut pos = 0usize;
    let mut size = size as i64;
    let mut addup = size % block as i64;
    if addup >= (block / 4) as i64 {
        addup = 0;
    }
    addup += size % 2;
    size -= addup;
    let mut limit = limit as i64;

    while size > 0 && limit > 0 {
        if size < block as i64 {
            block = size as usize;
        }
        let Some(chunk) = data.get(pos..pos + block) else { break };
        pos += block;
        let mut out_block = vec![0u8; block];
        let mut in_index = 0usize;
        for j in 0..2usize {
            let mut out_index = block as isize - j as isize - 1;
            let count = (block - j + 1) / 2;
            for _ in 0..count {
                if in_index >= chunk.len() {
                    break;
                }
                if out_index >= 0 && (out_index as usize) < block {
                    out_block[out_index as usize] = chunk[in_index] ^ key;
                }
                in_index += 1;
                out_index -= 2;
                key = key.wrapping_add(step);
            }
        }
        out.extend_from_slice(&out_block);
        limit -= block as i64;
        size -= block as i64;
    }

    size += addup;
    if size > 0 {
        let n = (size as usize).min(data.len().saturating_sub(pos));
        if n > 0 {
            out.extend_from_slice(&data[pos..pos + n]);
        }
    }
    out
}

/// LZSS decompression with a 0x2000-byte dictionary (13-bit offsets, 4-bit lengths).
fn lzss_decompress(data: &[u8]) -> Vec<u8> {
    let mut reader = BitReader::new(data);
    let mut dictionary = [0u8; 0x2000];
    let mut dic_index = 1usize;
    let mut out = Vec::new();

    loop {
        if reader.read(1) != 0 {
            let ch = reader.read(8) as u8;
            out.push(ch);
            dictionary[dic_index] = ch;
            dic_index = (dic_index + 1) & 0x1FFF;
        } else {
            let offset = reader.read(13) as usize;
            if offset == 0 {
                break;
            }
            let length = reader.read(4) as usize + 3;
            for i in 0..length {
                let ch = dictionary[(offset + i) & 0x1FFF];
                out.push(ch);
                dictionary[dic_index] = ch;
                dic_index = (dic_index + 1) & 0x1FFF;
            }
        }
        if out.len() > MAX_DECODED {
            break;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChapterFrame {
    /// TH10 and later: signature, version, checksum, size.
    Th10,
    /// TH9.5 / TH12.5: signature, version, size, checksum.
    Th095,
}

fn chapter_signature(layout: ImportLayout) -> &'static [u8; 2] {
    match layout {
        ImportLayout::Th095Scenes | ImportLayout::Th125Scenes => b"SC",
        ImportLayout::Th143Scenes | ImportLayout::Th165Weeks => b"SN",
        _ => b"CR",
    }
}

fn chapter_frame(layout: ImportLayout) -> ChapterFrame {
    match layout {
        ImportLayout::Th095Scenes | ImportLayout::Th125Scenes => ChapterFrame::Th095,
        _ => ChapterFrame::Th10,
    }
}

fn chapter_checksum_ok(size: i32, data: &[u8], checksum: u32) -> bool {
    let mut sum = 0u32;
    for byte in size.to_le_bytes() {
        sum = sum.wrapping_add(byte as u32);
    }
    for &byte in data {
        sum = sum.wrapping_add(byte as u32);
    }
    sum == checksum
}

fn th095_checksum_ok(signature: [u8; 2], version: u16, size: i32, data: &[u8], checksum: u32) -> bool {
    if data.len() % 4 != 0 {
        return false;
    }
    let sig_ver = u32::from_le_bytes([signature[0], signature[1], version as u8, (version >> 8) as u8]);
    let mut sum = sig_ver.wrapping_add(size as u32);
    for chunk in data.chunks_exact(4) {
        sum = sum.wrapping_add(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    sum == checksum
}

fn read_u32(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

/// Split decoded score-file bytes into chapters. Only chapters with a valid
/// checksum and an uppercase two-letter signature are kept.
fn parse_chapters(decoded: &[u8], frame: ChapterFrame) -> Result<Vec<([u8; 2], Vec<u8>)>, String> {
    let mut chapters = Vec::new();
    let mut pos = 0usize;
    while pos + 12 <= decoded.len() {
        let signature = [decoded[pos], decoded[pos + 1]];
        let version = u16::from_le_bytes([decoded[pos + 2], decoded[pos + 3]]);
        let (checksum_at, size_at) = match frame {
            ChapterFrame::Th10 => (4usize, 8usize),
            ChapterFrame::Th095 => (8usize, 4usize),
        };
        let checksum = read_u32(decoded, pos + checksum_at);
        let size = read_i32(decoded, pos + size_at);
        if !(12..=i32::MAX).contains(&size) || pos + size as usize > decoded.len() {
            return Err("The score file is corrupted (bad chapter table).".into());
        }
        let data = &decoded[pos + 12..pos + size as usize];
        let valid = match frame {
            ChapterFrame::Th10 => chapter_checksum_ok(size, data, checksum),
            ChapterFrame::Th095 => th095_checksum_ok(signature, version, size, data, checksum),
        };
        if valid && signature[0].is_ascii_uppercase() && signature[1].is_ascii_uppercase() {
            chapters.push((signature, data.to_vec()));
        }
        pos += size as usize;
    }
    if chapters.is_empty() {
        return Err("The score file contains no chapters.".into());
    }
    Ok(chapters)
}

/// Decrypt and decompress the score container, then return its chapters as
/// `(signature, data)` pairs (only chapters with a valid checksum are kept).
fn decode_chapters(file: &[u8], frame: ChapterFrame) -> Result<Vec<([u8; 2], Vec<u8>)>, String> {
    if file.len() < 24 {
        return Err("This file is too small to be a Touhou score file.".into());
    }
    let read_i32 = |off: usize| i32::from_le_bytes([file[off], file[off + 1], file[off + 2], file[off + 3]]);

    let all_size_std = read_i32(4);
    let enc_std = read_i32(16);
    let dec_std = read_i32(20);
    let standard = all_size_std as usize == file.len()
        && enc_std > 0
        && enc_std as usize == file.len() - 24
        && dec_std > 0;
    let (header_len, enc, dec) = if standard {
        (24usize, enc_std as usize, dec_std as usize)
    } else {
        if file.len() < 44 {
            return Err("The score file header is invalid or the file is corrupted.".into());
        }
        let enc_ext = read_i32(36);
        let dec_ext = read_i32(40);
        if enc_ext <= 0 || dec_ext <= 0 || enc_ext as usize > file.len() - 44 {
            return Err("The score file header is invalid or the file is corrupted.".into());
        }
        (44usize, enc_ext as usize, dec_ext as usize)
    };
    if dec > MAX_DECODED {
        return Err("The score file is too large or corrupted.".into());
    }

    let body = &file[header_len..header_len + enc];
    let decrypted = decrypt(body, enc, THCRYPT_KEY, THCRYPT_STEP, THCRYPT_BLOCK, enc);
    let decoded = lzss_decompress(&decrypted);
    if decoded.len() != dec {
        return Err("The score file is corrupted (decoded size mismatch).".into());
    }

    parse_chapters(&decoded, frame)
}

fn read_i32(data: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

fn shot_index(
    key: &str,
    chara: i32,
    mode: usize,
    stone: Option<i32>,
    season: Option<i32>,
) -> Option<usize> {
    let table = onecc::table(key)?;
    let idx = match key {
        "th6" | "th7" | "th8" | "th10" | "th11" | "th12" | "th13" | "th14" | "th18" => {
            usize::try_from(chara).ok().filter(|&i| i < table.shots.len())?
        }
        "th9" => {
            // Score file character order: Reimu, Marisa, Sakuya, Youmu, Reisen,
            // Cirno, Lyrica, Mystia, Tewi, Yuuka, Aya, Medicine, Komachi, Eiki,
            // Merlin, Lunasa. Table row order differs after Reisen.
            const MAP: [usize; 16] = [0, 1, 2, 3, 4, 10, 13, 11, 12, 8, 6, 7, 5, 9, 14, 15];
            let c = usize::try_from(chara).ok().filter(|&i| i < MAP.len())?;
            MAP[c]
        }
        "th15" => {
            let c = usize::try_from(chara).ok().filter(|&i| i < 4)?;
            c * 2 + mode
        }
        "th16" => {
            // Score file character order: Reimu, Cirno, Aya, Marisa. Row order:
            // Reimu, Marisa, Cirno, Aya, with four seasonal shots each.
            let c = usize::try_from(chara).ok().filter(|&i| i < 4)?;
            let base = match c {
                0 => 0,
                1 => 8,
                2 => 12,
                3 => 4,
                _ => return None,
            };
            let s = usize::try_from(season?).ok().filter(|&i| i <= 4)?;
            if s == 4 {
                // Extra has no subshot choice. Keep its clear on the first row
                // of the character's four seasonal rows in the tracker.
                base
            } else {
                base + s
            }
        }
        "th17" => usize::try_from(chara).ok().filter(|&i| i < 9)?,
        "th20" => {
            let c = usize::try_from(chara).ok().filter(|&i| i < 2)?;
            let s = usize::try_from(stone?).ok().filter(|&i| i < 8)?;
            c * 8 + s
        }
        _ => return None,
    };
    (idx < table.shots.len()).then_some(idx)
}

/// XOR stream used by TH6-TH9 score files after any ThCrypt layer, plus the
/// file checksum stored at offset 2.
fn xor_decrypt(data: &mut [u8]) -> bool {
    if data.len() < 4 {
        return false;
    }
    let mut checksum = 0u32;
    let mut temp = 0u8;
    for index in 2..data.len() {
        temp = temp.wrapping_add(data[index - 1]);
        temp = (temp >> 5) | (temp << 3);
        data[index] ^= temp;
        if index > 3 {
            checksum = checksum.wrapping_add(data[index] as u32);
        }
    }
    (checksum as u16) == u16::from_le_bytes([data[2], data[3]])
}

/// TH6-TH9 chapter frame: 4-byte signature, 16-bit total size, 16-bit size2,
/// then data. The total size includes the 8-byte chapter header.
fn parse_legacy_chapters(
    decoded: &[u8],
    start: usize,
) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if start >= decoded.len() {
        return None;
    }
    let mut chapters = Vec::new();
    let mut pos = start;
    while pos < decoded.len() {
        if pos + 8 > decoded.len() {
            return None;
        }
        let sig = [decoded[pos], decoded[pos + 1], decoded[pos + 2], decoded[pos + 3]];
        let size = i16::from_le_bytes([decoded[pos + 4], decoded[pos + 5]]);
        if size < 8 {
            return None;
        }
        let end = pos + size as usize;
        if end > decoded.len() {
            return None;
        }
        chapters.push((sig, decoded[pos + 8..end].to_vec()));
        pos = end;
    }
    (!chapters.is_empty()).then_some(chapters)
}

fn decode_lzss_legacy(
    data: &[u8],
    header_size: usize,
    decoded_all: i32,
    decoded_body: i32,
    encoded_body: i32,
) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if encoded_body <= 0 || decoded_body < 0 || decoded_all != header_size as i32 + decoded_body {
        return None;
    }
    if header_size + encoded_body as usize != data.len() {
        return None;
    }
    let body = lzss_decompress(&data[header_size..header_size + encoded_body as usize]);
    if body.len() != decoded_body as usize {
        return None;
    }
    let mut decoded = data[..header_size].to_vec();
    decoded.extend_from_slice(&body);
    parse_legacy_chapters(&decoded, header_size)
}

fn decode_th06(file: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if file.len() < 0x14 {
        return None;
    }
    let mut data = file.to_vec();
    if !xor_decrypt(&mut data) {
        return None;
    }
    if i16::from_le_bytes([data[4], data[5]]) != 0x0010
        || read_i32(&data, 8) != 0x14
        || read_i32(&data, 16) as usize != data.len()
    {
        return None;
    }
    let chapters = parse_legacy_chapters(&data, 0x14)?;
    if !chapters.iter().any(|(sig, _)| *sig == *b"TH6K")
        || !chapters.iter().any(|(sig, _)| *sig == *b"CLRD")
    {
        return None;
    }
    Some(chapters)
}

fn decode_th07(file: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if file.len() < 0x1C {
        return None;
    }
    let mut data = file.to_vec();
    if !xor_decrypt(&mut data) {
        return None;
    }
    if i16::from_le_bytes([data[4], data[5]]) != 0x000B || read_i32(&data, 8) != 0x1C {
        return None;
    }
    let chapters = decode_lzss_legacy(
        &data,
        0x1C,
        read_i32(&data, 16),
        read_i32(&data, 20),
        read_i32(&data, 24),
    )?;
    if !chapters.iter().any(|(sig, _)| *sig == *b"CLRD") {
        return None;
    }
    Some(chapters)
}

fn decode_th08(file: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if file.len() < 0x1C {
        return None;
    }
    let mut data = decrypt(file, file.len(), 0x59, 0x79, 0x0100, 0x0C00);
    if !xor_decrypt(&mut data) {
        return None;
    }
    if i16::from_le_bytes([data[4], data[5]]) != 0x0001 || read_i32(&data, 8) != 0x1C {
        return None;
    }
    let chapters = decode_lzss_legacy(
        &data,
        0x1C,
        read_i32(&data, 16),
        read_i32(&data, 20),
        read_i32(&data, 24),
    )?;
    if !chapters.iter().any(|(sig, _)| *sig == *b"CLRD") {
        return None;
    }
    Some(chapters)
}

fn decode_th09(file: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if file.len() < 0x18 {
        return None;
    }
    let mut data = decrypt(file, file.len(), 0x3A, 0xCD, 0x0100, 0x0C00);
    if !xor_decrypt(&mut data) {
        return None;
    }
    if i16::from_le_bytes([data[4], data[5]]) != 0x0004 || read_i32(&data, 8) != 0x18 {
        return None;
    }
    let chapters = decode_lzss_legacy(
        &data,
        0x18,
        read_i32(&data, 12),
        read_i32(&data, 16),
        read_i32(&data, 20),
    )?;
    if !chapters.iter().any(|(sig, _)| *sig == *b"PLST") {
        return None;
    }
    Some(chapters)
}

fn collect_legacy_hscr(
    chapters: &[([u8; 4], Vec<u8>)],
    key: &str,
    chara_off: usize,
    level_off: usize,
    stage_off: usize,
    continue_off: Option<usize>,
    levels: usize,
    one_credit: &mut BTreeSet<(usize, usize)>,
    continued: &mut BTreeSet<(usize, usize)>,
) {
    let need = stage_off + 1;
    for (sig, data) in chapters {
        if *sig != *b"HSCR" || data.len() < need {
            continue;
        }
        if data[stage_off] != 99 {
            continue; // full clear only
        }
        let level = data[level_off] as usize;
        if level >= levels {
            continue;
        }
        let Some(shot) = shot_index(key, data[chara_off] as i32, 0, None, None) else { continue };
        let was_continued = continue_off
            .and_then(|off| data.get(off..off + 2))
            .map(|b| u16::from_le_bytes([b[0], b[1]]) != 0)
            .unwrap_or(false);
        if was_continued {
            continued.insert((shot, level));
        } else {
            one_credit.insert((shot, level));
        }
    }
}

const TH09_PLAY_STATUS_COUNTS_OFFSET: usize = 0x74;

fn collect_th09_clears(
    chapters: &[([u8; 4], Vec<u8>)],
    levels: usize,
    one_credit: &mut BTreeSet<(usize, usize)>,
) {
    for (sig, data) in chapters {
        if *sig != *b"PLST" || data.len() < TH09_PLAY_STATUS_COUNTS_OFFSET + 16 * 24 {
            continue;
        }
        for chara in 0..16usize {
            let Some(shot) = shot_index("th9", chara as i32, 0, None, None) else { continue };
            for level in 0..levels.min(5) {
                let off = TH09_PLAY_STATUS_COUNTS_OFFSET + chara * 24 + level * 4;
                if read_i32(data, off) > 0 {
                    one_credit.insert((shot, level));
                }
            }
        }
    }
}

fn collect_legacy(
    key: &str,
    chapters: &[([u8; 4], Vec<u8>)],
    save: &mut OneccSave,
) -> ImportSummary {
    let mut one_credit = BTreeSet::new();
    let mut continued = BTreeSet::new();
    let levels = onecc::table(key).map(|t| t.difficulties.len()).unwrap_or(0);
    match key {
        "th6" => collect_legacy_hscr(
            chapters, key, 8, 9, 10, None, levels, &mut one_credit, &mut continued,
        ),
        "th7" => collect_legacy_hscr(
            chapters, key, 12, 13, 14, Some(30), levels, &mut one_credit, &mut continued,
        ),
        "th8" => collect_legacy_hscr(
            chapters, key, 12, 13, 14, Some(30), levels, &mut one_credit, &mut continued,
        ),
        "th9" => collect_th09_clears(chapters, levels, &mut one_credit),
        _ => {}
    }
    apply_clears(key, &one_credit, &continued, false, save)
}

fn import_legacy_score(file: &[u8], save: &mut OneccSave) -> Option<ImportSummary> {
    if let Some(chapters) = decode_th06(file) {
        return Some(collect_legacy("th6", &chapters, save));
    }
    if let Some(chapters) = decode_th07(file) {
        return Some(collect_legacy("th7", &chapters, save));
    }
    if let Some(chapters) = decode_th08(file) {
        return Some(collect_legacy("th8", &chapters, save));
    }
    if let Some(chapters) = decode_th09(file) {
        return Some(collect_legacy("th9", &chapters, save));
    }
    None
}

fn collect_rankings(
    data: &[u8],
    key: &str,
    record_size: usize,
    levels: usize,
    bases: &[usize],
    difficulties: usize,
    one_credit: &mut BTreeSet<(usize, usize)>,
    continued: &mut BTreeSet<(usize, usize)>,
) {
    let chara = read_i32(data, 0);
    let tracked_levels = levels.min(difficulties);
    for (mode, &base) in bases.iter().enumerate() {
        let fixed_shot = if key == "th16" {
            // Every TH16 record has its own sub-season.
            if shot_index(key, chara, mode, None, Some(0)).is_none() {
                continue;
            }
            None
        } else {
            let Some(shot) = shot_index(key, chara, mode, None, None) else { continue };
            Some(shot)
        };
        for level in 0..tracked_levels {
            for rank in 0..10usize {
                let off = base + (level * 10 + rank) * record_size;
                let Some(rec) = data.get(off..off + record_size) else { continue };
                let date = u32::from_le_bytes([
                    rec[DATE_OFFSET],
                    rec[DATE_OFFSET + 1],
                    rec[DATE_OFFSET + 2],
                    rec[DATE_OFFSET + 3],
                ]);
                if date == 0 || rec[STAGE_OFFSET] < CLEAR_STAGE {
                    continue; // unused entry or not a clear
                }
                let shot = match fixed_shot {
                    Some(shot) => shot,
                    None => {
                        let season = read_i32(rec, TH16_SEASON_OFFSET);
                        let Some(shot) = shot_index(key, chara, mode, None, Some(season)) else { continue };
                        shot
                    }
                };
                if rec[CONTINUE_OFFSET] == 0 {
                    one_credit.insert((shot, level));
                } else {
                    continued.insert((shot, level));
                }
            }
        }
    }
}

fn collect_th20_counters(
    data: &[u8],
    difficulties: usize,
    one_credit: &mut BTreeSet<(usize, usize)>,
    continued: &mut BTreeSet<(usize, usize)>,
) {
    if data.len() < TH20_NO_CONTINUE_OFFSET + difficulties * 4 {
        return;
    }
    let Some(shot) = shot_index("th20", read_i32(data, 0), 0, Some(read_i32(data, 4)), None) else { return };
    for level in 0..difficulties {
        let clears = read_i32(data, TH20_CLEARS_OFFSET + level * 4);
        let no_continue = read_i32(data, TH20_NO_CONTINUE_OFFSET + level * 4);
        if no_continue > 0 {
            one_credit.insert((shot, level));
        } else if clears > 0 {
            continued.insert((shot, level));
        }
    }
}

// Number of scenes in each level/day, in the order of the official
// SpellCards tables (also the order of the per-scene score records).
const TH095_SCENES: &[usize] = &[6, 6, 8, 9, 8, 8, 8, 8, 8, 8, 8];
const TH125_SCENES: &[usize] = &[6, 6, 8, 7, 8, 8, 7, 8, 8, 8, 8, 8, 9, 9];
const TH143_SCENES: &[usize] = &[6, 6, 7, 7, 8, 8, 8, 7, 8, 10];
const TH165_SCENES: &[usize] = &[
    2, 4, 3, 4, 3, 3, 1, 7, 4, 4, 6, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 4,
];
/// Days covered by each TH16.5 column: Normal Week, Wrong Week, Nightmare
/// Week and Diary (which is stored as NightmareDiary in the score file).
const TH165_WEEKS: &[(usize, usize)] = &[(0, 7), (7, 14), (14, 21), (21, 22)];
// TH12.8 ClearData: route (4 bytes), 5 levels x 10 x 32-byte score records,
// TotalPlayCount and PlayTime, then 5 clear counters (Easy..Extra).
const TH128_CLEAR_COUNTS_OFFSET: usize = 4 + 5 * 10 * 32 + 4 + 4;

fn collect_th095_scenes(chapters: &[Vec<u8>], one_credit: &mut BTreeSet<(usize, usize)>) {
    let mut cleared = BTreeSet::new();
    for data in chapters {
        if data.len() != 0x54 {
            continue;
        }
        let number = read_u32(data, 0) as usize;
        let level = number / 10;
        let scene = number % 10;
        let Some(&count) = TH095_SCENES.get(level) else { continue };
        if scene >= count {
            continue;
        }
        // A scene is cleared when it has a positive high score (STB stores no
        // separate success flag).
        if read_i32(data, 4) > 0 {
            cleared.insert((level, scene));
        }
    }
    for (level, &count) in TH095_SCENES.iter().enumerate() {
        if (0..count).all(|scene| cleared.contains(&(level, scene))) {
            one_credit.insert((0, level));
        }
    }
}

fn collect_th125_scenes(chapters: &[Vec<u8>], one_credit: &mut BTreeSet<(usize, usize)>) {
    let mut cleared = BTreeSet::new();
    for data in chapters {
        if data.len() != 0x3C {
            continue;
        }
        let number = read_u32(data, 0) as usize;
        let level = number / 10;
        let scene = number % 10;
        let Some(&count) = TH125_SCENES.get(level) else { continue };
        let chara = read_i32(data, 12);
        if scene >= count || !(0..2).contains(&chara) {
            continue;
        }
        let trial = read_i32(data, 20);
        let first_success = read_i32(data, 24);
        if trial > 0 && first_success > 0 {
            cleared.insert((chara as usize, level, scene));
        }
    }
    for (level, &count) in TH125_SCENES.iter().enumerate() {
        for chara in 0..2usize {
            if (0..count).all(|scene| cleared.contains(&(chara, level, scene))) {
                one_credit.insert((chara, level));
            }
        }
    }
}

fn collect_th128_routes(chapters: &[Vec<u8>], one_credit: &mut BTreeSet<(usize, usize)>) {
    for data in chapters {
        if data.len() != 0x660 {
            continue;
        }
        let route = read_i32(data, 0);
        if !(0..6).contains(&route) {
            continue;
        }
        for level in 0..5usize {
            if read_i32(data, TH128_CLEAR_COUNTS_OFFSET + level * 4) > 0 {
                one_credit.insert((route as usize, level));
            }
        }
    }
}

fn collect_th143_scenes(chapters: &[Vec<u8>], one_credit: &mut BTreeSet<(usize, usize)>) {
    let mut cleared = BTreeSet::new();
    for data in chapters {
        if data.len() != 0x308 {
            continue;
        }
        let number = read_i32(data, 0);
        if !(1..=75).contains(&number) {
            continue;
        }
        // ClearCounts follows Number: 9 items, NoItem and Total.
        let cleared_any = (0..11).any(|item| read_i32(data, 4 + item * 4) > 0);
        if cleared_any {
            cleared.insert((number - 1) as usize);
        }
    }
    let mut start = 0usize;
    for (day, &count) in TH143_SCENES.iter().enumerate() {
        if (start..start + count).all(|scene| cleared.contains(&scene)) {
            one_credit.insert((0, day));
        }
        start += count;
    }
}

fn collect_th185_stages(
    chapters: &[Vec<u8>],
    levels: usize,
    one_credit: &mut BTreeSet<(usize, usize)>,
) {
    // The flag is written only on a normal run, not on practice or continued
    // runs, so a set flag maps directly to a 1CC cell.
    let need = TH185_RECORD_BASE + TH185_GROUPS * TH185_SCENE_SLOTS * 8;
    let levels = levels.min(TH185_LEVELS);
    for data in chapters {
        if data.len() < need {
            continue;
        }
        for group in 0..TH185_GROUPS {
            for scene in 1..=levels {
                let k = group * TH185_SCENE_SLOTS + scene;
                let off = TH185_RECORD_BASE + k * 8 + TH185_CLEAR_OFFSET;
                if data[off] != 0 {
                    one_credit.insert((0, scene - 1));
                }
            }
        }
    }
}

fn collect_th165_weeks(chapters: &[Vec<u8>], one_credit: &mut BTreeSet<(usize, usize)>) {
    let mut cleared = BTreeSet::new();
    for data in chapters {
        if data.len() != 0x228 {
            continue;
        }
        let number = read_i32(data, 0);
        if !(0..103).contains(&number) {
            continue;
        }
        if read_i32(data, 4) > 0 {
            cleared.insert(number as usize);
        }
    }
    let mut start = 0usize;
    for (week, &(day_start, day_end)) in TH165_WEEKS.iter().enumerate() {
        let count: usize = TH165_SCENES[day_start..day_end].iter().sum();
        if (start..start + count).all(|scene| cleared.contains(&scene)) {
            one_credit.insert((0, week));
        }
        start += count;
    }
}

fn import_chapters(spec: &GameSpec, chapters: &[Vec<u8>], save: &mut OneccSave) -> ImportSummary {
    let Some(table) = onecc::table(spec.key) else {
        return ImportSummary {
            game_key: spec.key.into(),
            title: onecc::title(spec.key),
            ..Default::default()
        };
    };
    let mut one_credit = BTreeSet::new();
    let mut continued = BTreeSet::new();

    match spec.layout {
        ImportLayout::Rankings { record_size, levels, bases } => {
            for data in chapters {
                if data.len() < 4 {
                    continue;
                }
                collect_rankings(
                    data, spec.key, record_size, levels, bases, table.difficulties.len(),
                    &mut one_credit, &mut continued,
                );
            }
        }
        ImportLayout::Th20Counters => {
            for data in chapters {
                if data.len() < 4 {
                    continue;
                }
                collect_th20_counters(data, table.difficulties.len(), &mut one_credit, &mut continued);
            }
        }
        ImportLayout::Th095Scenes => collect_th095_scenes(chapters, &mut one_credit),
        ImportLayout::Th125Scenes => collect_th125_scenes(chapters, &mut one_credit),
        ImportLayout::Th128Routes => collect_th128_routes(chapters, &mut one_credit),
        ImportLayout::Th143Scenes => collect_th143_scenes(chapters, &mut one_credit),
        ImportLayout::Th165Weeks => collect_th165_weeks(chapters, &mut one_credit),
        ImportLayout::Th185Stages => {
            collect_th185_stages(chapters, table.difficulties.len(), &mut one_credit)
        }
    }

    let scene_based = matches!(
        spec.layout,
        ImportLayout::Th095Scenes
            | ImportLayout::Th125Scenes
            | ImportLayout::Th128Routes
            | ImportLayout::Th143Scenes
            | ImportLayout::Th165Weeks
    );
    apply_clears(spec.key, &one_credit, &continued, scene_based, save)
}

fn apply_clears(
    key: &str,
    one_credit: &BTreeSet<(usize, usize)>,
    continued: &BTreeSet<(usize, usize)>,
    scene_based: bool,
    save: &mut OneccSave,
) -> ImportSummary {
    let Some(table) = onecc::table(key) else {
        return ImportSummary {
            game_key: key.into(),
            title: onecc::title(key),
            ..Default::default()
        };
    };
    let mut summary = ImportSummary {
        game_key: key.into(),
        title: onecc::title(key),
        scene_based,
        ..Default::default()
    };

    for (is_one_credit, cells) in [(true, one_credit), (false, continued)] {
        for &(shot, level) in cells {
            if !is_one_credit && one_credit.contains(&(shot, level)) {
                continue;
            }
            let Some(shot_name) = table.shots.get(shot) else { continue };
            let Some(diff_name) = table.difficulties.get(level) else { continue };
            let existing = save.get(key, shot_name, diff_name);
            if existing.trim().is_empty() {
                if is_one_credit {
                    save.set(key, shot_name, diff_name, onecc::CLEAR_LABEL);
                    summary.new_clears += 1;
                } else {
                    summary.continued_skipped += 1;
                }
            } else if onecc::is_clear(existing) {
                summary.already_marked += 1;
            } else {
                summary.notes_kept += 1;
            }
        }
    }
    summary
}

/// Standard score-file name that sits beside a game executable.
pub fn default_score_file(key: &str) -> Option<&'static str> {
    match key {
        "th6" | "th7" | "th8" | "th9" => Some("score.dat"),
        "th9.5" => Some("scoreth095.dat"),
        "th10" => Some("scoreth10.dat"),
        "th11" => Some("scoreth11.dat"),
        "th12" => Some("scoreth12.dat"),
        "th12.5" => Some("scoreth125.dat"),
        "th12.8" => Some("scoreth128.dat"),
        "th13" => Some("scoreth13.dat"),
        "th14" => Some("scoreth14.dat"),
        "th14.3" => Some("scoreth143.dat"),
        "th15" => Some("scoreth15.dat"),
        "th16" => Some("scoreth16.dat"),
        "th16.5" => Some("scoreth165.dat"),
        "th17" => Some("scoreth17.dat"),
        "th18" => Some("scoreth18.dat"),
        "th18.5" => Some("scoreth185.dat"),
        "th20" => Some("scoreth20.dat"),
        _ => None,
    }
}

/// Folder name under `AppData/Roaming/ShanghaiAlice` for a game, when known.
pub fn shanghai_alice_dir(key: &str) -> Option<&'static str> {
    match key {
        "th6" => Some("th06"),
        "th7" => Some("th07"),
        "th8" => Some("th08"),
        "th9" => Some("th09"),
        "th9.5" => Some("th095"),
        "th10" => Some("th10"),
        "th11" => Some("th11"),
        "th12" => Some("th12"),
        "th12.5" => Some("th125"),
        "th12.8" => Some("th128"),
        "th13" => Some("th13"),
        "th14" => Some("th14"),
        "th14.3" => Some("th143"),
        "th15" => Some("th15"),
        "th16" => Some("th16"),
        "th16.5" => Some("th165"),
        "th17" => Some("th17"),
        "th18" => Some("th18"),
        "th18.5" => Some("th185"),
        "th19" => Some("th19"),
        "th20" => Some("th20"),
        _ => None,
    }
}

/// Score file name used in the ShanghaiAlice folder for a game.
pub fn shanghai_alice_score_file(key: &str) -> Option<&'static str> {
    match key {
        "th6" => Some("score06.dat"),
        _ => default_score_file(key),
    }
}

/// Import one-credit clears from a Touhou score file into `save`.
pub fn import_score_file(path: &Path, save: &mut OneccSave) -> Result<ImportSummary, String> {
    let file = std::fs::read(path).map_err(|e| format!("Could not read the score file: {e}"))?;
    if file.len() < 4 {
        return Err("This file is too small to be a Touhou score file.".into());
    }
    let signature: [u8; 4] = [file[0], file[1], file[2], file[3]];
    if signature == *b"91HT" || signature == *b"TH91" {
        return Err("Touhou 19 score files are not supported for import yet.".into());
    }
    if let Some(spec) = SPECS.iter().find(|s| *s.signature == signature) {
        let chapters = decode_chapters(&file, chapter_frame(spec.layout))?;
        let wanted = chapter_signature(spec.layout);
        let clear_chapters: Vec<Vec<u8>> = chapters
            .into_iter()
            .filter(|(sig, _)| sig == wanted)
            .map(|(_, data)| data)
            .collect();
        if clear_chapters.is_empty() {
            return Err("No clear data was found in this score file.".into());
        }
        return Ok(import_chapters(spec, &clear_chapters, save));
    }
    if let Some(summary) = import_legacy_score(&file, save) {
        return Ok(summary);
    }
    Err(
        "This is not a supported Touhou score file. Pick a score file such as \
         scoreth10.dat, scoreth20.dat or score.dat for Touhou 6-9 \
         (game archives like th20.dat cannot be imported)."
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        bytes: Vec<u8>,
        current: u8,
        bits: u8,
    }

    impl BitWriter {
        fn new() -> Self {
            Self { bytes: Vec::new(), current: 0, bits: 0 }
        }
        fn write(&mut self, value: u32, num: u32) {
            for i in (0..num).rev() {
                self.current = (self.current << 1) | ((value >> i) & 1) as u8;
                self.bits += 1;
                if self.bits == 8 {
                    self.bytes.push(self.current);
                    self.current = 0;
                    self.bits = 0;
                }
            }
        }
        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.current <<= 8 - self.bits;
                self.bytes.push(self.current);
            }
            self.bytes
        }
    }

    #[test]
    fn lzss_decodes_literals_and_end_marker() {
        let mut w = BitWriter::new();
        for ch in b"ABC" {
            w.write(1, 1);
            w.write(*ch as u32, 8);
        }
        w.write(0, 1);
        w.write(0, 13);
        let packed = w.finish();
        assert_eq!(lzss_decompress(&packed), b"ABC");
    }

    #[test]
    fn synthetic_th16_and_th17_import_split_shot_types() {
        let mut save = OneccSave::default();
        let put_record = |data: &mut [u8], base: usize, season: Option<i32>| {
            data[base..base + 4].copy_from_slice(&1_000_000u32.to_le_bytes());
            data[base + STAGE_OFFSET] = CLEAR_STAGE;
            data[base + CONTINUE_OFFSET] = 0;
            data[base + DATE_OFFSET..base + DATE_OFFSET + 4]
                .copy_from_slice(&1_756_000_000u32.to_le_bytes());
            if let Some(season) = season {
                put_i32(data, base + TH16_SEASON_OFFSET, season);
            }
        };
        let make_th16 = |chara: i32, entries: &[(usize, i32)]| {
            let mut data = vec![0u8; 4 + 7 * 10 * 32];
            put_i32(&mut data, 0, chara);
            for &(level, season) in entries {
                let base = 4 + level * 10 * 32;
                put_record(&mut data, base, Some(season));
            }
            data
        };
        // Reimu: Normal with Winter sub-season, Hard with Summer, Extra with
        // Doyou (Full, index 4) which stays on the main-season row.
        let chapters = vec![make_th16(0, &[(1, 3), (2, 1), (4, 4)])];
        let summary = import_chapters(spec("th16"), &chapters, &mut save);
        assert_eq!(save.get("th16", "Reimu Winter", "Normal"), "1CC");
        assert_eq!(save.get("th16", "Reimu Summer", "Hard"), "1CC");
        assert_eq!(save.get("th16", "Reimu Spring", "Extra"), "1CC");
        assert_eq!(save.get("th16", "Reimu Winter", "Hard"), "");
        assert_eq!(save.get("th16", "Reimu", "Normal"), "");
        assert_eq!(summary.new_clears, 3);

        let make_th17 = |chara: i32, level: usize| {
            let mut data = vec![0u8; 4 + 7 * 10 * 32];
            put_i32(&mut data, 0, chara);
            put_record(&mut data, 4 + level * 10 * 32, None);
            data
        };
        // chara 3 = Marisa Wolf, chara 8 = Youmu Eagle.
        let chapters = vec![make_th17(3, 2), make_th17(8, 3)];
        let summary = import_chapters(spec("th17"), &chapters, &mut save);
        assert_eq!(save.get("th17", "Marisa Wolf", "Hard"), "1CC");
        assert_eq!(save.get("th17", "Youmu Eagle", "Lunatic"), "1CC");
        assert_eq!(save.get("th17", "Marisa", "Hard"), "");
        assert_eq!(summary.new_clears, 2);
    }

    #[test]
    fn synthetic_th20_chapter_imports_only_one_credit_clears_and_keeps_notes() {
        // TH20 profile data after the 12-byte record header: character (0),
        // stone (4), 7 x 10 x 40-byte score records at +12, statistics at
        // data offset 0x76A4. The statistics block is the source of truth.
        let mut data = vec![0u8; 0x7AE8 - 12];
        data[0..4].copy_from_slice(&0i32.to_le_bytes()); // Reimu
        data[4..8].copy_from_slice(&0i32.to_le_bytes()); // first stone
        let put_rank = |data: &mut [u8], level: usize, rank: usize, stage: u8, cont: u8, date: i64| {
            let off = 12 + (level * 10 + rank) * 40;
            data[off..off + 8].copy_from_slice(&1_000_000i64.to_le_bytes());
            data[off + 8] = stage;
            data[off + 9] = cont;
            data[off + 24..off + 32].copy_from_slice(&date.to_le_bytes());
        };
        // A final-stage game over can look like stage 6, one credit, in the
        // score list. It must not become a 1CC when the clear counter is 0.
        put_rank(&mut data, 1, 0, 6, 0, 1_756_000_000);
        // Main clear records can also keep stage 6; the clear counter marks them.
        put_rank(&mut data, 2, 0, 6, 0, 1_756_000_000);
        let put_counts = |data: &mut [u8], level: usize, clears: i32, no_continue: i32| {
            let a = TH20_CLEARS_OFFSET + level * 4;
            let b = TH20_NO_CONTINUE_OFFSET + level * 4;
            data[a..a + 4].copy_from_slice(&clears.to_le_bytes());
            data[b..b + 4].copy_from_slice(&no_continue.to_le_bytes());
        };
        put_counts(&mut data, 0, 1, 1); // Easy: one-credit clear
        put_counts(&mut data, 1, 2, 0); // Normal: clears, but all continued
        put_counts(&mut data, 2, 1, 1); // Hard: one-credit clear (note exists)
        put_counts(&mut data, 3, 0, 0); // Lunatic: no clear
        put_counts(&mut data, 4, 1, 1); // Extra: one-credit clear
        let spec = SPECS.iter().find(|s| s.key == "th20").unwrap();
        let mut save = OneccSave::default();
        save.set("th20", "Reimu Scarlet Devil", "Hard", "Boss 5");
        let summary = import_chapters(spec, &[data], &mut save);
        let table = onecc::table("th20").unwrap();
        let shot = table.shots[0];
        assert_eq!(save.get("th20", shot, "Easy"), "1CC");
        assert_eq!(save.get("th20", shot, "Normal"), "");
        assert_eq!(save.get("th20", shot, "Hard"), "Boss 5");
        assert_eq!(save.get("th20", shot, "Lunatic"), "");
        assert_eq!(save.get("th20", shot, "Extra"), "1CC");
        assert_eq!(summary.new_clears, 2);
        assert_eq!(summary.notes_kept, 1);
        assert_eq!(summary.continued_skipped, 1);
    }

    #[test]
    fn th16_extra_maps_to_the_first_seasonal_row_of_each_character() {
        // Score-file character order: Reimu (0), Cirno (1), Aya (2), Marisa (3).
        assert_eq!(shot_index("th16", 0, 0, None, Some(4)), Some(0));
        assert_eq!(shot_index("th16", 3, 0, None, Some(4)), Some(4));
        assert_eq!(shot_index("th16", 1, 0, None, Some(4)), Some(8));
        assert_eq!(shot_index("th16", 2, 0, None, Some(4)), Some(12));
        assert_eq!(shanghai_alice_dir("th14"), Some("th14"));
        assert_eq!(shanghai_alice_dir("th16.5"), Some("th165"));
        assert_eq!(shanghai_alice_score_file("th6"), Some("score06.dat"));
        assert_eq!(shanghai_alice_score_file("th16"), Some("scoreth16.dat"));
    }

    fn th095_chapter(sig: [u8; 2], version: u16, size: i32, data: &[u8]) -> Vec<u8> {
        let sig_ver = u32::from_le_bytes([sig[0], sig[1], version as u8, (version >> 8) as u8]);
        let mut sum = sig_ver.wrapping_add(size as u32);
        for chunk in data.chunks_exact(4) {
            sum = sum.wrapping_add(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let mut out = Vec::new();
        out.extend_from_slice(&sig);
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&sum.to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn th10_chapter(sig: [u8; 2], version: u16, data: &[u8]) -> Vec<u8> {
        let size = (data.len() + 12) as i32;
        let mut sum = 0u32;
        for byte in size.to_le_bytes() {
            sum = sum.wrapping_add(byte as u32);
        }
        for &byte in data {
            sum = sum.wrapping_add(byte as u32);
        }
        let mut out = Vec::new();
        out.extend_from_slice(&sig);
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&sum.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn put_i32(data: &mut [u8], off: usize, value: i32) {
        data[off..off + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn spec(key: &str) -> &'static GameSpec {
        SPECS.iter().find(|s| s.key == key).unwrap()
    }

    #[test]
    fn recognizes_photo_spinoff_signatures() {
        for (key, sig) in [
            ("th9.5", b"TH95"),
            ("th12.5", b"T125"),
            ("th12.8", b"T821"),
            ("th14.3", b"T341"),
            ("th16.5", b"T561"),
        ] {
            assert_eq!(spec(key).signature, sig);
        }
        assert_eq!(*chapter_signature(spec("th9.5").layout), *b"SC");
        assert_eq!(*chapter_signature(spec("th14.3").layout), *b"SN");
        assert_eq!(*chapter_signature(spec("th12.8").layout), *b"CR");
        assert!(chapter_frame(spec("th12.5").layout) == ChapterFrame::Th095);
        assert!(chapter_frame(spec("th16.5").layout) == ChapterFrame::Th10);
    }

    #[test]
    fn parses_both_chapter_frames_and_checks_checksums() {
        let mut data = vec![0u8; 0x54];
        put_i32(&mut data, 0, 7);
        put_i32(&mut data, 4, 12345);
        let mut bytes = th095_chapter(*b"SC", 1, 0x60, &data);
        let chapters = parse_chapters(&bytes, ChapterFrame::Th095).unwrap();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].0, *b"SC");
        assert_eq!(chapters[0].1, data);
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(parse_chapters(&bytes, ChapterFrame::Th095).is_err());

        let route_data = vec![0u8; 0x660];
        let bytes = th10_chapter(*b"CR", 3, &route_data);
        let chapters = parse_chapters(&bytes, ChapterFrame::Th10).unwrap();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].0, *b"CR");
    }

    #[test]
    fn synthetic_th095_imports_only_fully_cleared_levels() {
        let mut chapters = Vec::new();
        let make = |level: usize, scene: usize, high: i32| {
            let mut d = vec![0u8; 0x54];
            put_i32(&mut d, 0, (level * 10 + scene) as i32);
            put_i32(&mut d, 4, high);
            d
        };
        for scene in 0..6 {
            chapters.push(make(0, scene, 100));
        }
        for scene in 0..5 {
            chapters.push(make(1, scene, 100));
        }
        for scene in 0..8 {
            chapters.push(make(10, scene, 100));
        }
        let mut save = OneccSave::default();
        let summary = import_chapters(spec("th9.5"), &chapters, &mut save);
        assert_eq!(save.get("th9.5", "Aya", "Level 1"), "1CC");
        assert_eq!(save.get("th9.5", "Aya", "Level 2"), "");
        assert_eq!(save.get("th9.5", "Aya", "EX"), "1CC");
        assert_eq!(summary.new_clears, 2);
        assert!(summary.scene_based);
    }

    #[test]
    fn synthetic_th125_imports_cleared_levels_per_character() {
        let make = |level: usize, scene: usize, chara: i32, trial: i32, success: i32| {
            let mut d = vec![0u8; 0x3C];
            put_i32(&mut d, 0, (level * 10 + scene) as i32);
            put_i32(&mut d, 12, chara);
            put_i32(&mut d, 20, trial);
            put_i32(&mut d, 24, success);
            d
        };
        let mut chapters = Vec::new();
        for scene in 0..6 {
            chapters.push(make(0, scene, 0, 2, 1)); // Aya clears Level 1
        }
        for scene in 0..5 {
            chapters.push(make(0, scene, 1, 2, 1)); // Hatate misses one scene
        }
        for scene in 0..6 {
            chapters.push(make(1, scene, 1, 2, 1)); // Hatate clears Level 2
        }
        for scene in 0..6 {
            chapters.push(make(2, scene, 0, 2, 0)); // Aya never succeeded
        }
        let mut save = OneccSave::default();
        let summary = import_chapters(spec("th12.5"), &chapters, &mut save);
        assert_eq!(save.get("th12.5", "Aya", "Level 1"), "1CC");
        assert_eq!(save.get("th12.5", "Hatate", "Level 1"), "");
        assert_eq!(save.get("th12.5", "Aya", "Level 2"), "");
        assert_eq!(save.get("th12.5", "Hatate", "Level 2"), "1CC");
        assert_eq!(save.get("th12.5", "Aya", "Level 3"), "");
        assert_eq!(summary.new_clears, 2);
    }

    #[test]
    fn synthetic_th143_imports_only_fully_cleared_days() {
        let make = |number: i32, clear: bool| {
            let mut d = vec![0u8; 0x308];
            put_i32(&mut d, 0, number);
            if clear {
                put_i32(&mut d, 4 + 10 * 4, 1); // Total clear count
            }
            d
        };
        let mut chapters = Vec::new();
        for number in 1..=6 {
            chapters.push(make(number, true)); // Day 1 complete
        }
        for number in 7..=11 {
            chapters.push(make(number, true)); // Day 2 misses scene 6
        }
        for number in 66..=75 {
            chapters.push(make(number, true)); // Last Day complete
        }
        let mut save = OneccSave::default();
        let summary = import_chapters(spec("th14.3"), &chapters, &mut save);
        assert_eq!(save.get("th14.3", "Seija", "Day 1"), "1CC");
        assert_eq!(save.get("th14.3", "Seija", "Day 2"), "");
        assert_eq!(save.get("th14.3", "Seija", "Last Day"), "1CC");
        assert_eq!(summary.new_clears, 2);
    }

    #[test]
    fn synthetic_th165_imports_weeks_only_when_all_days_are_cleared() {
        let make = |number: i32, clear: bool| {
            let mut d = vec![0u8; 0x228];
            put_i32(&mut d, 0, number);
            put_i32(&mut d, 4, if clear { 1 } else { 0 });
            d
        };
        let mut chapters = Vec::new();
        for number in 0..20 {
            chapters.push(make(number, true)); // Normal Week complete
        }
        for number in 20..57 {
            chapters.push(make(number, number != 56)); // Wrong Week misses one scene
        }
        for number in 57..99 {
            chapters.push(make(number, true)); // Nightmare Week complete
        }
        for number in 99..103 {
            chapters.push(make(number, true)); // Diary complete
        }
        let mut save = OneccSave::default();
        let summary = import_chapters(spec("th16.5"), &chapters, &mut save);
        assert_eq!(save.get("th16.5", "Sumireko", "Normal Week"), "1CC");
        assert_eq!(save.get("th16.5", "Sumireko", "Wrong Week"), "");
        assert_eq!(save.get("th16.5", "Sumireko", "Nightmare Week"), "1CC");
        assert_eq!(save.get("th16.5", "Sumireko", "Diary"), "1CC");
        assert_eq!(summary.new_clears, 3);
    }

    #[test]
    fn synthetic_th185_imports_cleared_markets() {
        let make = |flags: &[(usize, usize)]| {
            let mut d = vec![0u8; 0x13154];
            for &(group, scene) in flags {
                let k = group * TH185_SCENE_SLOTS + scene;
                d[TH185_RECORD_BASE + k * 8 + TH185_CLEAR_OFFSET] = 1;
            }
            d
        };
        let data = make(&[(0, 1), (1, 3), (4, 4), (6, 9), (0, 0), (0, 10)]);
        let mut save = OneccSave::default();
        save.set("th18.5", "Marisa", "2nd Market", "Route note");
        let summary = import_chapters(spec("th18.5"), &[data], &mut save);
        assert_eq!(save.get("th18.5", "Marisa", "Tutorial"), "1CC");
        assert_eq!(save.get("th18.5", "Marisa", "1st Market"), "");
        assert_eq!(save.get("th18.5", "Marisa", "2nd Market"), "Route note");
        assert_eq!(save.get("th18.5", "Marisa", "3rd Market"), "1CC");
        assert_eq!(save.get("th18.5", "Marisa", "Challenge"), "1CC");
        assert_eq!(summary.new_clears, 3);
        assert_eq!(summary.notes_kept, 1);
        assert!(!summary.scene_based);
    }

    #[test]
    fn synthetic_th128_imports_cleared_routes_and_difficulties() {
        let make = |route: i32, counts: [i32; 5]| {
            let mut d = vec![0u8; 0x660];
            put_i32(&mut d, 0, route);
            for (level, &count) in counts.iter().enumerate() {
                put_i32(&mut d, TH128_CLEAR_COUNTS_OFFSET + level * 4, count);
            }
            d
        };
        let chapters = vec![
            make(0, [1, 0, 2, 0, 0]), // A1
            make(3, [0, 1, 0, 0, 0]), // B2
            make(6, [0, 0, 0, 0, 1]), // Extra route has no row
        ];
        let mut save = OneccSave::default();
        let summary = import_chapters(spec("th12.8"), &chapters, &mut save);
        assert_eq!(save.get("th12.8", "Cirno A1", "Easy"), "1CC");
        assert_eq!(save.get("th12.8", "Cirno A1", "Normal"), "");
        assert_eq!(save.get("th12.8", "Cirno A1", "Hard"), "1CC");
        assert_eq!(save.get("th12.8", "Cirno B2", "Normal"), "1CC");
        assert_eq!(summary.new_clears, 3);
    }

    fn legacy_chapter(sig: [u8; 4], data: &[u8]) -> Vec<u8> {
        let size = (8 + data.len()) as i16;
        let mut out = Vec::new();
        out.extend_from_slice(&sig);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn xor_encrypt(plain: &[u8]) -> Vec<u8> {
        let mut out = plain.to_vec();
        let mut temp = 0u8;
        for i in 2..plain.len() {
            temp = temp.wrapping_add(plain[i - 1]);
            temp = (temp >> 5) | (temp << 3);
            out[i] = plain[i] ^ temp;
        }
        out
    }

    #[test]
    fn legacy_th06_to_th09_imports_clears() {
        let hscr = |len: usize,
                    chara_off: usize,
                    level_off: usize,
                    stage_off: usize,
                    cont_off: Option<usize>,
                    chara: u8,
                    level: u8,
                    stage: u8,
                    continued: u16|
         -> ([u8; 4], Vec<u8>) {
            let mut d = vec![0u8; len];
            d[chara_off] = chara;
            d[level_off] = level;
            d[stage_off] = stage;
            if let Some(off) = cont_off {
                d[off..off + 2].copy_from_slice(&continued.to_le_bytes());
            }
            (*b"HSCR", d)
        };
        let mut save = OneccSave::default();

        // TH06: chara 2 = Marisa A, level 1 = Normal, stage 99 = All Clear.
        let chapters = vec![hscr(20, 8, 9, 10, None, 2, 1, 99, 0)];
        let summary = collect_legacy("th6", &chapters, &mut save);
        assert_eq!(save.get("th6", "Marisa A", "Normal"), "1CC");
        assert_eq!(summary.new_clears, 1);

        // TH07: continue count at data offset 30; Phantasm is level 5.
        let chapters = vec![
            hscr(32, 12, 13, 14, Some(30), 1, 4, 99, 0),
            hscr(32, 12, 13, 14, Some(30), 2, 2, 99, 1),
            hscr(32, 12, 13, 14, Some(30), 5, 5, 99, 0),
        ];
        let summary = collect_legacy("th7", &chapters, &mut save);
        assert_eq!(save.get("th7", "Reimu B", "Extra"), "1CC");
        assert_eq!(save.get("th7", "Marisa A", "Hard"), "");
        assert_eq!(save.get("th7", "Sakuya B", "Phantasm"), "1CC");
        assert_eq!(summary.new_clears, 2);
        assert_eq!(summary.continued_skipped, 1);

        // TH08: chara 4 = Reimu, chara 11 = Yuyuko, stage 99 = All Clear.
        let chapters = vec![
            hscr(352, 12, 13, 14, Some(30), 4, 3, 99, 0),
            hscr(352, 12, 13, 14, Some(30), 11, 4, 99, 0),
            hscr(352, 12, 13, 14, Some(30), 0, 2, 99, 2),
        ];
        let summary = collect_legacy("th8", &chapters, &mut save);
        assert_eq!(save.get("th8", "Reimu", "Lunatic"), "1CC");
        assert_eq!(save.get("th8", "Yuyuko", "Extra"), "1CC");
        assert_eq!(save.get("th8", "Reimu & Yukari", "Hard"), "");
        assert_eq!(summary.new_clears, 2);
        assert_eq!(summary.continued_skipped, 1);

        // TH09: PLST clear counts. Enum chara 6 = Lyrica, 10 = Aya.
        let mut plst = vec![0u8; 500];
        put_i32(&mut plst, 116 + 6 * 24 + 2 * 4, 1);
        put_i32(&mut plst, 116 + 10 * 24, 2);
        put_i32(&mut plst, 116 + 0 * 24 + 4 * 4, 1);
        let chapters = vec![(*b"PLST", plst)];
        let summary = collect_legacy("th9", &chapters, &mut save);
        assert_eq!(save.get("th9", "Lyrica", "Hard"), "1CC");
        assert_eq!(save.get("th9", "Aya", "Easy"), "1CC");
        assert_eq!(save.get("th9", "Reimu", "Extra"), "1CC");
        assert_eq!(summary.new_clears, 3);
    }

    #[test]
    fn decodes_synthetic_th06_container() {
        let hscr_data = {
            let mut d = vec![0u8; 20];
            d[8] = 0;
            d[9] = 1;
            d[10] = 99;
            d
        };
        let mut body = Vec::new();
        body.extend(legacy_chapter(*b"TH6K", &[0x10, 0, 0, 0]));
        body.extend(legacy_chapter(*b"HSCR", &hscr_data));
        body.extend(legacy_chapter(*b"CLRD", &[0u8; 16]));
        let mut decoded = vec![0u8; 20];
        decoded.extend(body);
        decoded[4..6].copy_from_slice(&0x0010i16.to_le_bytes());
        decoded[8..12].copy_from_slice(&0x14i32.to_le_bytes());
        let len = decoded.len() as i32;
        decoded[16..20].copy_from_slice(&len.to_le_bytes());
        let sum = decoded[4..]
            .iter()
            .fold(0u32, |acc, &b| acc.wrapping_add(b as u32));
        decoded[2..4].copy_from_slice(&(sum as u16).to_le_bytes());

        let encoded = xor_encrypt(&decoded);
        let chapters = decode_th06(&encoded).unwrap();
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].0, *b"TH6K");
        assert_eq!(chapters[1].0, *b"HSCR");
        assert_eq!(chapters[1].1, hscr_data);
        assert_eq!(chapters[2].0, *b"CLRD");
    }

    #[test]
    fn rejects_unknown_files() {
        let mut save = OneccSave::default();
        let err = import_score_file(Path::new("this-file-does-not-exist.dat"), &mut save).unwrap_err();
        assert!(err.contains("Could not read"));
    }
}
