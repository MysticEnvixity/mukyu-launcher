//! Automatic thprac injection on game launch.
//!
//! When a thprac executable (or a folder containing one) is configured, the
//! launcher starts the game normally and then runs `thprac --attach <pid>`.
//! Both thprac-C7 and newer upstream thprac attach silently with that command
//! and exit by themselves, so no thprac window or process stays behind.
//!
//! Games started through thcrap (for example `th10 (thpatch-en).exe`) start
//! helper processes first and the real game later. The launcher waits for the
//! real game process and attaches to that process.
//!
//! Upstream thprac 2.3.1.1 has a bug in its `--attach` code: when it restarts
//! itself with administrator rights (the "Run thprac as administrator" setting),
//! `--attach` reports "invalid PID", falls back to opening the thprac launcher
//! window, and cannot be closed by the launcher. So for upstream thprac the
//! launcher gives it a temporary settings folder without administrator rights:
//! the attach then works, thprac exits by itself, and no window stays open.
//! The in-game thprac still uses the user's normal settings.
//!
//! Success is checked by reading the thprac signature that thprac writes into
//! the game process, not by looking at thprac's log files.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long to wait after the game process appears before attaching.
const ATTACH_DELAY: Duration = Duration::from_millis(1500);
/// How long to wait for the real game process to start. A thcrap start can
/// take a few seconds, and thcrap may show an update notice that the player
/// has to close first.
const GAME_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
/// How long thprac may run before the launcher closes it.
const ATTACH_TIMEOUT: Duration = Duration::from_secs(5);
const ATTACH_POLL: Duration = Duration::from_millis(250);
/// Poll interval while watching a game for a manual thprac attach.
const WATCH_POLL: Duration = Duration::from_millis(500);
/// After thprac exits, wait up to this long for the signature.
const ATTACH_POLL_TRIES: u32 = 40;
const FOLDER_CANDIDATES: &[&str] = &["thprac.exe", "thprac64.exe", "thprac32.exe", "thprac-C7.exe"];
/// `'CARP'` in little-endian memory order ("PRAC"). thprac writes this marker
/// into the game's PE header before it loads itself, and uses it to detect a
/// game that already has thprac attached.
const THPRAC_SIG: u32 = u32::from_le_bytes(*b"PRAC");

#[derive(Default, Serialize, Deserialize)]
struct ThpracConfig {
    #[serde(default)]
    path: String,
}

fn config_file() -> PathBuf {
    crate::paths::config_dir().join("thprac.json")
}

/// Raw saved value; may be empty or point to a path that no longer exists.
pub fn saved_path() -> String {
    std::fs::read_to_string(config_file()).map(|text| parse_path(&text)).unwrap_or_default()
}

fn parse_path(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').trim();
    if let Ok(cfg) = serde_json::from_str::<ThpracConfig>(text) {
        return cfg.path;
    }
    // A hand-edited file often uses single backslashes ("C:\Users\..."),
    // which is not valid JSON. Read the path text as written.
    let Some(rest) = text.split_once("\"path\"").and_then(|(_, r)| r.split_once(':')).map(|(_, r)| r) else {
        return String::new();
    };
    let Some(mut chars) = rest.trim_start().strip_prefix('"').map(str::chars) else {
        return String::new();
    };
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('/') => out.push('/'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => break,
            },
            '"' => break,
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Saved thprac executable, if the path still resolves to a file.
pub fn configured() -> Option<PathBuf> {
    resolve(&saved_path())
}

/// Validate `input` (an executable or a folder that holds one) and save it.
pub fn set_path(input: &str) -> Result<PathBuf, String> {
    let exe = resolve(input).ok_or_else(|| {
        format!(
            "No thprac executable was found at \"{}\". Choose thprac.exe or the folder that holds it.",
            input.trim()
        )
    })?;
    let cfg = ThpracConfig { path: exe.display().to_string() };
    crate::util::write_json_atomic(&config_file(), &cfg).map_err(|e| format!("Could not save the thprac path: {e}"))?;
    Ok(exe)
}

pub fn clear_path() {
    let _ = crate::util::write_json_atomic(&config_file(), &ThpracConfig::default());
}

/// Resolve the configured path: either an executable file or a folder that
/// contains a thprac executable.
pub fn resolve(input: &str) -> Option<PathBuf> {
    let trimmed = input.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if !path.is_dir() {
        return None;
    }
    for name in FOLDER_CANDIDATES {
        let candidate = path.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let entries = std::fs::read_dir(path).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| {
                        let lower = n.to_ascii_lowercase();
                        lower.contains("thprac") && lower.ends_with(".exe")
                    })
                    .unwrap_or(false)
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

/// thprac-C7 and thprac variants use their file name to tell them apart.
fn is_c7(exe: &Path) -> bool {
    exe.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase().contains("c7"))
        .unwrap_or(false)
}

/// Make sure `thprac_admin_rights` is false in a thprac settings file text.
fn force_admin_rights_false(text: &str) -> String {
    let key = "\"thprac_admin_rights\"";
    if let Some(pos) = text.find(key) {
        let Some(colon) = text[pos + key.len()..].find(':') else {
            return text.to_string();
        };
        let value_pos = pos + key.len() + colon + 1;
        let after = &text[value_pos..];
        let trimmed = after.trim_start();
        let start = value_pos + (after.len() - trimmed.len());
        if trimmed.starts_with("true") && !trimmed[4..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return format!("{}false{}", &text[..start], &trimmed[4..]);
        }
        if trimmed.starts_with('1') && !trimmed[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E') {
            return format!("{}false{}", &text[..start], &trimmed[1..]);
        }
        return text.to_string();
    }
    if let Some(i) = text.find('{') {
        return format!("{}\"thprac_admin_rights\": false,{}", &text[..=i], &text[i + 1..]);
    }
    "{\"thprac_admin_rights\": false}".to_string()
}

/// Create a temporary APPDATA folder for upstream thprac with the user's
/// settings but without administrator rights. Returns the APPDATA path.
fn prepare_official_env() -> Option<PathBuf> {
    let base = std::env::temp_dir().join(format!("mukyu-thprac-{:016x}", rand::random::<u64>()));
    let dir = base.join("thprac");
    std::fs::create_dir_all(&dir).ok()?;
    let source = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("thprac").join("settings.json"));
    let text = source.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let text = force_admin_rights_false(&text);
    if std::fs::write(dir.join("settings.json"), text).is_err() {
        let _ = std::fs::remove_dir_all(&base);
        return None;
    }
    Some(base)
}

fn normalize_path(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

/// The executable of the real game process for a configured game path.
///
/// When the configured file is a thcrap launcher (`th10 (thpatch-en).exe`),
/// the real game is the sibling `th10.exe`. When the configured file is the
/// game itself, this returns the configured path.
pub fn expected_game_exe(game_exe: &Path, game_key: &str) -> String {
    let dir = game_exe.parent().unwrap_or_else(|| Path::new(""));
    let mut names: Vec<String> = Vec::new();
    let compact = game_key.replace('.', "");
    names.push(format!("{compact}.exe"));
    if let Some(stem) = game_exe.file_stem().and_then(|s| s.to_str()) {
        if let Some((base, _)) = stem.split_once(" (") {
            names.push(format!("{base}.exe"));
        }
    }
    match game_key {
        // The original Touhou 6 executable has a Japanese file name.
        "th6" => {
            names.push("東方紅魔郷.exe".into());
            names.push("th06.exe".into());
        }
        "th7" => {
            names.push("東方妖々夢.exe".into());
            names.push("th07.exe".into());
        }
        "th7.5" => names.push("th075.exe".into()),
        "th8" => {
            names.push("東方永夜抄.exe".into());
            names.push("th08.exe".into());
        }
        "th9" => names.push("th09.exe".into()),
        "th9.5" => names.push("th095.exe".into()),
        "th17.5" => names.push("game.exe".into()),
        _ => {}
    }
    for name in &names {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return normalize_path(&candidate.to_string_lossy());
        }
    }
    // A thcrap launcher (name with " (") starts the real game from the same
    // folder. Some games use a localised file name (for example Touhou 6), so
    // look for the one executable that is not a helper or another launcher.
    let is_launcher = game_exe
        .file_stem()
        .and_then(|s| s.to_str())
        .map_or(false, |s| s.contains(" ("));
    if is_launcher {
        let mut found: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for path in entries.flatten().map(|e| e.path()) {
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let lower = name.to_ascii_lowercase();
                if !path.is_file() || !lower.ends_with(".exe") {
                    continue;
                }
                let skip = lower.contains(" (") || lower.contains("thcrap") || lower.contains("vpatch")
                    || lower.contains("custom") || lower.starts_with("thprac");
                if !skip {
                    found.push(path);
                }
            }
        }
        // Prefer an executable with a non-ASCII name (the original game).
        found.sort_by_key(|p| {
            let ascii = p.file_name().and_then(|n| n.to_str()).map_or(true, |n| n.is_ascii());
            (ascii, p.clone())
        });
        if let Some(path) = found.into_iter().next() {
            return normalize_path(&path.to_string_lossy());
        }
    }
    normalize_path(&game_exe.to_string_lossy())
}

/// True when the process `pid` is still running.
fn process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(handle) => {
                let _ = CloseHandle(handle);
                true
            }
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Full image path of a process, normalized for comparison.
fn image_path(pid: u32) -> Option<String> {
    #[cfg(windows)]
    unsafe {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        Some(normalize_path(&String::from_utf16_lossy(&buf[..len as usize])))
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// PIDs of all running processes whose image path is `expected` (normalized).
fn pids_with_image(expected: &str) -> Vec<u32> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        let mut pids = Vec::new();
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let pid = entry.th32ProcessID;
                    if pid != 0 && image_path(pid).map_or(false, |p| p == expected) {
                        pids.push(pid);
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        pids
    }
    #[cfg(not(windows))]
    {
        let _ = expected;
        Vec::new()
    }
}

/// PIDs of all running processes with the file name `name`.
fn pids_named(name: &str) -> Vec<u32> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        let mut pids = Vec::new();
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if exe_name.eq_ignore_ascii_case(name) {
                        pids.push(entry.th32ProcessID);
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        pids
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Vec::new()
    }
}

/// Wait for the real game process and return its PID.
///
/// `before` holds PIDs of the game executable that already ran before launch.
fn find_game_pid(launched_pid: u32, expected: &str, before: &[u32], timeout: Duration) -> Option<u32> {
    #[cfg(not(windows))]
    {
        let _ = (expected, before, timeout);
        return Some(launched_pid);
    }
    #[cfg(windows)]
    {
        let start = Instant::now();
        loop {
            if image_path(launched_pid).map_or(false, |p| p == expected) {
                return Some(launched_pid);
            }
            if let Some(pid) = pids_with_image(expected).into_iter().find(|p| *p == launched_pid || !before.contains(p)) {
                return Some(pid);
            }
            if process_alive(launched_pid) && expected == image_path(launched_pid).unwrap_or_default() {
                return Some(launched_pid);
            }
            if start.elapsed() >= timeout {
                return None;
            }
            std::thread::sleep(ATTACH_POLL);
        }
    }
}

/// True when the game process `pid` carries the thprac signature.
///
/// thprac writes `'CARP'` just before the PE header (`e_lfanew - 4`) of the
/// game process when it attaches. This works for thprac-C7 and for newer
/// upstream thprac, and does not depend on thprac's log files.
fn attached(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Module32FirstW, MODULEENTRY32W, TH32CS_SNAPMODULE,
        };
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};

        let Ok(proc) = OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, false, pid) else {
            return false;
        };
        let mut found = false;
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) {
            let mut entry = MODULEENTRY32W { dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
            if Module32FirstW(snap, &mut entry).is_ok() {
                let base = entry.modBaseAddr as usize;
                let mut e_lfanew = 0u32;
                let mut read = 0usize;
                let header_ok = ReadProcessMemory(
                    proc,
                    (base + 0x3c) as *const core::ffi::c_void,
                    &mut e_lfanew as *mut u32 as *mut core::ffi::c_void,
                    4,
                    Some(&mut read),
                )
                .is_ok()
                    && read == 4
                    && e_lfanew >= 4;
                if header_ok {
                    let mut sig = 0u32;
                    let addr = base + e_lfanew as usize - 4;
                    let sig_ok = ReadProcessMemory(
                        proc,
                        addr as *const core::ffi::c_void,
                        &mut sig as *mut u32 as *mut core::ffi::c_void,
                        4,
                        Some(&mut read),
                    )
                    .is_ok()
                        && read == 4;
                    found = sig_ok && sig == THPRAC_SIG;
                }
            }
            let _ = CloseHandle(snap);
        }
        let _ = CloseHandle(proc);
        found
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Wait briefly for the game to initialise, then attach thprac on a background
/// thread and report the outcome through `done`.
/// True when an `inject_async` success message means thprac is attached.
pub fn inject_succeeded(message: &str) -> bool {
    message.starts_with("thprac attached to ") || message.starts_with("thprac is already attached to ")
}

/// Watch a launched game for thprac attaching, even when the launcher did not
/// run thprac itself (auto-inject is off). `done` runs once, and only after
/// thprac's signature appears in the game process.
pub fn watch_attach_async(
    launched_pid: u32,
    game_exe: PathBuf,
    game_key: String,
    done: impl FnOnce() + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("thprac-watch".into()).spawn(move || {
        let expected = expected_game_exe(&game_exe, &game_key);
        let before = pids_with_image(&expected);
        let Some(pid) = find_game_pid(launched_pid, &expected, &before, GAME_WAIT_TIMEOUT) else {
            return;
        };
        while process_alive(pid) {
            if attached(pid) {
                done();
                return;
            }
            std::thread::sleep(WATCH_POLL);
        }
    });
}

/// Attach a newly chosen thprac executable to a game that is already running.
/// Used by the recovery action in the thprac error dialog.
pub fn retry_inject_async(
    exe: PathBuf,
    game_exe: PathBuf,
    game_key: String,
    game_title: String,
    done: impl FnOnce(Result<String, String>) + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("thprac-retry".into()).spawn(move || {
        let expected = expected_game_exe(&game_exe, &game_key);
        let Some(pid) = pids_with_image(&expected).into_iter().next() else {
            done(Err(format!("{game_title} is not running.")));
            return;
        };
        attach_to_pid_async(exe, pid, Duration::ZERO, game_title, done);
    });
}

pub fn inject_async(
    exe: PathBuf,
    launched_pid: u32,
    game_exe: PathBuf,
    game_key: String,
    game_title: String,
    done: impl FnOnce(Result<String, String>) + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("thprac-inject".into()).spawn(move || {
        let expected = expected_game_exe(&game_exe, &game_key);
        let before = pids_with_image(&expected);
        let pid = match find_game_pid(launched_pid, &expected, &before, GAME_WAIT_TIMEOUT) {
            Some(pid) => pid,
            None => {
                if process_alive(launched_pid) {
                    launched_pid
                } else {
                    done(Ok(format!("{game_title} closed before thprac could attach")));
                    return;
                }
            }
        };
        attach_to_pid_async(exe, pid, ATTACH_DELAY, game_title, done);
    });
}

fn attach_to_pid_async(
    exe: PathBuf,
    pid: u32,
    delay: Duration,
    game_title: String,
    done: impl FnOnce(Result<String, String>) + Send + 'static,
) {
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    if !process_alive(pid) {
        done(Ok(format!("{game_title} closed before thprac could attach")));
        return;
    }
    if attached(pid) {
        done(Ok(format!("thprac is already attached to {game_title} (PID {pid})")));
        return;
    }
    let exe_name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let before_tp = pids_named(&exe_name);
        let mut cmd = Command::new(&exe);
        cmd.arg("--attach").arg(pid.to_string());
        // Upstream thprac must not restart itself with administrator rights:
        // its elevated `--attach` fails and leaves its launcher window open.
        let temp_env = if is_c7(&exe) { None } else { prepare_official_env() };
        if let Some(dir) = &temp_env {
            cmd.env("APPDATA", dir);
        }
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
        crate::platform::no_window(&mut cmd);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                if let Some(dir) = temp_env {
                    let _ = std::fs::remove_dir_all(dir);
                }
                done(Err(format!("could not start thprac ({}): {e}", exe.display())));
                return;
            }
        };
        // thprac exits by itself after attaching. If it hangs, close it so no
        // hidden thprac process stays behind.
        let thprac_pid = child.id();
        let deadline = Instant::now() + ATTACH_TIMEOUT;
        let mut lingering = false;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
                _ => {
                    let _ = child.kill();
                    lingering = process_alive(thprac_pid);
                    break;
                }
            }
        }
        if let Some(dir) = temp_env {
            let _ = std::fs::remove_dir_all(dir);
        }
        for _ in 0..ATTACH_POLL_TRIES {
            if attached(pid) {
                done(Ok(format!("thprac attached to {game_title} (PID {pid})")));
                return;
            }
            if !process_alive(pid) {
                done(Ok(format!("{game_title} closed before thprac could attach")));
                return;
            }
            std::thread::sleep(ATTACH_POLL);
        }
        // Report any new thprac process that is still open.
        let mut helpers: Vec<u32> = pids_named(&exe_name)
            .into_iter()
            .filter(|p| *p != thprac_pid && !before_tp.contains(p))
            .collect();
        if lingering {
            helpers.push(thprac_pid);
        }
        let mut msg = format!("thprac did not attach to {game_title}. Check that thprac supports this game.");
        if !helpers.is_empty() {
            let list = helpers.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
            msg.push_str(&format!(" A thprac process (PID {list}) is still open. Close it by hand."));
        }
    done(Err(msg));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_missing_path_is_ignored() {
        assert!(resolve("").is_none());
        assert!(resolve("   ").is_none());
        assert!(resolve(r"C:\definitely-not-a-real-thprac-path\thprac.exe").is_none());
    }

    #[test]
    fn saved_path_reads_json_and_hand_edited_files() {
        let json = "{\n  \"path\": \"C:\\\\Tools\\\\thprac.exe\"\n}\n";
        assert_eq!(parse_path(json), r"C:\Tools\thprac.exe");
        let sloppy = "{\n  \"path\": \"C:\\Tools\\thprac.exe\"\n}\n";
        assert_eq!(parse_path(sloppy), r"C:\Tools\thprac.exe");
        assert_eq!(parse_path(&ThpracConfig::default().path), "");
        assert_eq!(parse_path("not json"), "");
    }

    #[test]
    fn official_settings_never_keep_admin_rights() {
        let real = "{\n\t\"backspace_menu_chord\": 64,\n\t\"thprac_admin_rights\": true,\n}";
        let out = force_admin_rights_false(real);
        assert!(out.contains("\"thprac_admin_rights\": false"));
        assert!(out.contains("\"backspace_menu_chord\": 64"));
        assert!(!out.contains("true"));
        assert_eq!(force_admin_rights_false("{}"), "{\"thprac_admin_rights\": false,}");
        assert_eq!(force_admin_rights_false(""), "{\"thprac_admin_rights\": false}");
        assert!(is_c7(Path::new(r"C:\Users\me\Documents\thprac-C7.exe")));
        assert!(!is_c7(Path::new(r"C:\Users\me\Downloads\thprac.v2.3.1.1.exe")));
    }

    #[test]
    fn thcrap_launcher_maps_to_the_real_game_executable() {
        let dir = std::env::temp_dir().join(format!("mukyu-thprac-test-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("th10 (thpatch-en).exe"), b"").unwrap();
        let stub = dir.join("th10 (thpatch-en).exe");
        // No th10.exe yet: the configured file is used as-is.
        assert!(expected_game_exe(&stub, "th10").ends_with("th10 (thpatch-en).exe"));
        std::fs::write(dir.join("th10.exe"), b"").unwrap();
        assert!(expected_game_exe(&stub, "th10").ends_with("\\th10.exe"));

        // Touhou 6: thcrap stub, helper files and the Japanese game exe.
        for name in ["th06 (thpatch-en).exe", "th06 custom (thpatch-en).exe", "custom.exe", "vpatch.exe", "東方紅魔郷.exe"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let th6_stub = dir.join("th06 (thpatch-en).exe");
        assert_eq!(expected_game_exe(&th6_stub, "th6"), normalize_path(&dir.join("東方紅魔郷.exe").to_string_lossy()));
        // Unknown game keys also use the stem before " (".
        std::fs::write(dir.join("mygame.exe"), b"").unwrap();
        assert!(expected_game_exe(&dir.join("mygame (patch).exe"), "custom-1").ends_with("\\mygame.exe"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
