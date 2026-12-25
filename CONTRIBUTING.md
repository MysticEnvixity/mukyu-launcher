# Contributing

Thanks for your interest in improving this project. This guide explains how this
fork relates to upstream, everything this fork adds, and how to build, test and
send changes.

## About this fork

This repository ([MysticEnvixity/mukyu-launcher](https://github.com/MysticEnvixity/mukyu-launcher))
is **Mukyu Launcher 2.0.5**, a fork of [Mukyu Launcher](https://github.com/Lyrilika/mukyu-launcher)
by Lyrilika, maintained by MysticEnvixity, licensed under the **GNU Affero General Public License, version 3 or
any later version (AGPL-3.0-or-later)**. The original launcher - game library,
music player and BGM playback, Print Works reader, theming, controller support,
updates, packaging and upstream tooling - is the work of the upstream project and
its contributors. This fork only adds to it.

**This fork and its 2.0.5 changes were made with AI tools (Freebuff).** See
[DISCLOSURE.md](DISCLOSURE.md) for details.

This fork is not affiliated with or endorsed by the upstream project or its
maintainers. When reporting bugs that also exist upstream, please consider
reporting them to [upstream issues](https://github.com/Lyrilika/mukyu-launcher/issues)
as well, and do not assume upstream maintainers support the additions made here.

## Download folders

The `x64/` and `x86/` folders at the root of this repository hold ready-to-run
Windows builds of version 2.0.5 for 64-bit and 32-bit Windows. They are made
from this source with the Windows build steps in the README and
`packaging/windows/stage.ps1`. Do not edit them by hand; `scripts/release_refresh.ps1`
replaces them from a successful Windows build run and then verifies the release.

## What this fork adds

Everything below was added on top of upstream Mukyu Launcher. Nothing that was
already part of upstream was removed.

### Clears tab (clear tracker)

A tracker for Touhou clears, opened from the **Clears** tab (renamed from
"1CCs"):

- **Games covered:** every built-in game except Touhou 6 New Classic, in release
  order: PC-98 TH1–TH5, mainline TH6–TH20, fighting games TH7.5, TH10.5, TH12.3,
  TH13.5, TH14.5, TH15.5, TH17.5, TH12.8 (Great Fairy Wars), and the spinoff
  shooters TH9.5, TH12.5, TH14.3, TH16.5, TH18.5.
  - Mainline, PC-98, fighting games and TH12.8 have difficulty columns
    (Easy/Normal/Hard/Lunatic, plus Extra/Phantasm where the game has them) and
    rows for shot types, characters or routes. TH12.8 has rows `Cirno A1` to
    `Cirno C2`; fighting games use their character rosters.
  - Spinoff shooters have the character on the left and levels/days/markets as
    the columns: TH9.5 `Aya` (Level 1–10, EX), TH12.5 `Aya` and `Hatate`
    (Level 1–12, EX, Spoiler), TH14.3 `Seija` (Day 1–9, Last Day), TH16.5
    `Sumireko` (Normal Week, Wrong Week, Nightmare Week, Diary), TH18.5 `Marisa` (Tutorial, 1st–6th
    Market, End of Market, Challenge).
  - Extra columns for TH2, TH4, TH5, TH7, TH9 and TH13. TH1 and TH3 have no
    Extra column.
  - TH15 split into separate Pointdevice and Legacy rows for every character
    (8 rows).
  - TH16 split into character + season rows (16 rows: Spring, Summer, Autumn,
    Winter for each character). TH17 split into character + animal spirit rows
    (9 rows: Wolf, Otter, Eagle for each character). Old character-only rows
    move to the main-season / Wolf row when loaded.
  - TH19 without an Extra column.
  - TH20 with one row per character x Incident Stone (16 rows; stones: Scarlet
    Devil, Creature Red, Snow Blossom, Blue Season, Yellow Subterranean,
    Imperishable Moon, Beast Hardiness, Shintoism Wind).
- **Hidden games:** games hidden in the library settings (`hidden_games`) are
  left out of the Clears tab, its header totals and the Stats tab. The list is
  reloaded when the Clears tab opens.
- **Clickable suggestions:** click a next-clear suggestion to open that game's
  table, expand it, and scroll to the suggested cell. Active filters and search
  text are cleared if they hide the game.
- **Free-text cells:** click a cell and type whatever you like (for example a
  clear term, a progress note such as `Boss 6`, or anything else). The old
  click-to-cycle presets were replaced. Right-click a cell to toggle it between
  `1CC` and empty. Clicking outside the cell (or pressing Enter/Escape) ends
  editing.
- **Keyboard navigation:** arrow keys move the selected cell across rows,
  columns and games (folded games are skipped). Enter edits the selected cell.
- **Folding:** click a game's title bar to fold/unfold its table. The folded state
  is saved. **Expand all** and **Collapse all** buttons are in the toolbar.
- **Summary stats:** the header shows cleared cells/total cells and completed
  games/total games across all games, updated live.
- **Next clears:** a panel above the tables suggests up to three empty cells
  from the player's own clears. It offers the next difficulty on a row already
  cleared, and the same difficulty on another game with a similar table style.
  Missing games between two same-difficulty clears are preferred. It updates
  after edits and score imports, and ignores hidden games, custom notes and
  cells that already contain text.
- **Status filters:** All / In progress / Completed / Not started chips.
- **Live search:** searches game titles, shot/character names and the text typed
  into cells. Combines with the status filters, with an empty-state message when
  nothing matches.
- **Persistence:** saved automatically to
  `%APPDATA%\mukyulauncher\onecc.json` (`games` and `collapsed`). Hand-edited or
  stale entries that do not match the built-in tables are dropped on load.
- **Keyboard/typing details:** Enter, Escape or clicking outside a cell finishes
  editing. Search is Rust-side and resets when the tab is reloaded.
- **Score file import:** the **Import score file…** button in the Clears toolbar
  reads a Touhou score file (`scoreth10.dat` … `scoreth20.dat`, the legacy
  `score.dat` of TH6–TH9, or the `score*.dat` file of the matching game) and
  fills in one-credit clears.
  - Supported games: TH6–TH20, including the spinoff shooters TH9.5, TH12.5,
    TH12.8, TH14.3, TH16.5 and TH18.5. TH19 is not supported yet.
  - Main games and TH20: score files do not record lives or bombs used, so only
    full clears with `ContinueCount == 0` (or the TH20 no-continue counters) are
    imported, as `1CC`. Runs that continued are skipped. TH6 has no continue
    count, TH9 stores clear counts per character/difficulty, and TH18.5 stores
    per-stage clear flags, so those files import any recorded clear as `1CC`.
  - Photo spinoffs: TH9.5 and TH12.5 import a level only when every scene of
    that level is cleared (per character for TH12.5). TH14.3 imports a day only
    when every scene of that day is cleared. TH16.5 marks a week only when every
    scene of all seven days in that week is cleared, and marks Diary only when
    every Diary scene is cleared. TH12.8 imports a route/difficulty cell when
    the route has a clear count above zero. Imported cells use `1CC`.
  - Existing tracker entries (including custom notes) are never overwritten; the
    summary shows how many clears were added, already marked, kept as notes and
    skipped because the run continued.
  - Before each import (one score file or **Import all**), the launcher saves a
    timestamped copy of the tracker in
    `%APPDATA%\mukyulauncher\onecc_backups\onecc-*.json`. Up to 20 recent backups
    are kept. **Import all** makes one backup for the whole batch. If the backup
    cannot be written, the import is cancelled and the tracker is not changed.
  - **Undo last import** (in the Clears header) restores the backup from the
    latest import, including clears, custom notes and collapsed cards. Undo is
    one-level: after one click it is disabled until another import, so a second
    click cannot restore an older backup and drop manual edits. Older backup
    files stay in `onecc_backups` for manual recovery.
  - The score file is only read; the game's own file is not changed.

### Recognised clear terms

Cells light up and count as clears, not just `1CC`:

- `1CC` uses the accent (purple) style. Every other recognised term uses a gold
  style. Other text stays as a plain custom note.
- Only `1CC`, `NB`, `NM`, `NMNB`, `NN` and `NNN` count as clear terms. Other
  text stays as a plain custom note.
- Typing a long form is normalised to the short form stored in the save file
  (for example `no miss` becomes `NM`, `no bomb` becomes `NB`).
- Every recognised term counts toward per-game clear counts, the header totals,
  status filters, the library card badge and the Stats tab.

| Stored label | Accepted input (lowercase; extra whitespace and hyphens/slashes as listed) |
| --- | --- |
| `1CC` | `1cc`, `1 cc`, `one credit clear` |
| `NM` | `nm`, `no miss`, `no-miss`, `nomiss`, `1lc`, `one life clear` (`1LC` is the same as no miss, so it is stored as `NM`) |
| `NB` | `nb`, `no bomb`, `no-bomb`, `nobomb` |
| `NMNB` | `nmnb`, `no miss no bomb`, `no-miss no-bomb`, `nomiss nobomb`, `no miss, no bomb`, `nm/nb`, `nm+nb`, `nm nb` |
| `NN` | `nn` |
| `NNN` | `nnn`, `no miss no bomb no focus`, `nmnb nf`, `nm nb nf`, `nmnbnf` |

The full table is `CLEAR_TERMS` in `src/onecc.rs`; add a row there to recognise
another term.

### Music tab additions

- The game dropdown lists all built-in Touhou games, not only games with a game
  file set. Selecting a game without a game file shows a message telling you to
  set its game file in the Games tab. When no game is selected, the first game
  with a game file set is selected by default.

### Game assets

- Touhou 6 New Classic uses `assets/covers/th6nc.png` for its cover and
  `assets/game_icons/th6nc.png` for its icon.

### thprac auto-inject

- **Setting:** **General → thprac → Choose thprac…** lets you pick the thprac
  executable (or a folder that holds one; `thprac.exe`, `thprac64.exe`,
  `thprac32.exe` and `thprac-C7.exe` are found by name, other `*thprac*.exe`
  files by search). **Clear** forgets it. The path is saved in
  `%APPDATA%\mukyulauncher\thprac.json` as `{"path": "..."}`. A hand-edited
  file with single backslashes (not strict JSON) is still read. The
  **Auto-inject thprac on launch** switch (default on) turns automatic attach on
  or off without forgetting the saved path. The **Close launcher after thprac
  injects** switch (default off) quits the launcher once thprac attaches. The
  **thprac error dialog** selector (default **Over games**) keeps the native
  dialog on top of fullscreen games; **In launcher** shows errors only in the
  dialog inside the Mukyu Launcher window. The General page scrolls and shows a
  scrollbar when the window is too short for all rows.
- **On launch:** when auto-inject is on, a game is started from the library and
  thprac is set, the launcher starts the game normally and attaches thprac in
  the background (see `src/thprac.rs`). Steam launches are skipped for
  auto-inject because the launcher does not own the game process. When
  close-after is on, the launcher watches every launch path (Steam games,
  auto-inject failures and auto-inject off) for thprac attaching by hand, and
  quits once the thprac signature appears. A watcher starts even when
  auto-inject also runs, and a guard makes sure quit runs only once.
- **thcrap games:** a thcrap launcher such as `th10 (thpatch-en).exe` starts
  helper processes (`thcrap_loader.exe`, `vpatch.exe`) and the real game
  (`th10.exe`) a few seconds later. The launcher looks for the sibling game
  executable of the configured file (for example `th10.exe` next to
  `th10 (thpatch-en).exe`), waits up to 60 seconds for its process, and
  attaches to that process instead of the launcher process. Special names:
  `th17.5` uses `game.exe`, Touhou 6-9 also check `th06.exe`..`th09.exe`.
- **Attach steps:** the launcher waits 1.5 seconds after the game process
  appears, then runs `thprac.exe --attach <game pid>`. Both `thprac-C7.exe`
  and newer upstream thprac attach silently with that command and exit by
  themselves, so no thprac window or process stays behind. If thprac does not
  exit within 5 seconds (for example when it opens its launcher window
  instead), the launcher closes it. If a thprac process is still open, the
  error names its PID so the player can close it.
- **Upstream thprac 2.3.1.1:** with the thprac setting "Run thprac as
  administrator" enabled, upstream thprac restarts itself elevated and its
  `--attach` fails with "invalid PID" (the injection still happens, but it
  then opens its launcher window and cannot be closed from a normal launcher).
  For non-C7 thprac executables (file name without `C7`) the launcher therefore
  sets `APPDATA` for the thprac process to a temporary folder that holds a copy
  of the user's `thprac\settings.json` with `thprac_admin_rights` forced to
  `false`. The attach then works, thprac exits on its own, and the temporary
  folder is deleted afterwards. The injected thprac inside the game still uses
  the user's normal settings.
- **Success check:** the launcher reads the thprac signature (`'CARP'`, stored
  as `PRAC` in memory) that thprac writes just before the game's PE header. It
  does not look at thprac's log files. A game that already has the signature is
  treated as attached.
- **Errors:** if the saved path is not found, if thprac cannot be started, or
  if the signature does not appear in the game process, a dialog says so. With
  the **thprac error dialog** setting on **Over games**, Windows uses a native
  task dialog that stays on top of fullscreen games without taking focus. The
  game stays fullscreen and the first click on **Choose thprac…** or **OK**
  hits the button. With **In launcher**, the error opens inside the Mukyu
  Launcher window and takes focus like other launcher dialogs. **Choose thprac…** opens the file
  picker (which takes focus from the game), saves the new executable and runs
  `retry_inject_async` against the running game. If the retry attaches and
  close-after is on, the launcher quits; otherwise a **thprac attached** dialog
  confirms it. On other platforms the Slint dialog
  has the same buttons. The signature check keeps polling for up to 10 seconds
  after thprac exits. A successful auto-inject shows no dialog so the game
  keeps focus.

### Game Library additions

- **Hide games:** each game's settings dialog has a hide/show button. Hidden
  games are stored in `%APPDATA%\mukyulauncher\ui_settings.json` under
  `hidden_games` (and `show_hidden_games`). Hidden cards disappear from the
  library, and the settings dialog closes after hiding.
- **Reveal hidden games:** an eye button next to the "Game Library" title toggles
  showing hidden games. Hidden cards get a "Hidden" badge and are dimmed.
- **Unhide all:** when hidden games are being shown, a button appears next to the
  eye toggle (`Unhide N games`) that clears the hidden list in one click.
- **Library search:** a "Search games" box in the library header filters cards
  live by title or key, combining with hidden-game filtering, with an empty-state
  message.
- **Clear badge on cards:** tracker games show a `Clears x/y` pill on the cover
  (for example `Clears 5/20`). Counters refresh when returning to the Games tab
  and seed from `onecc.json` at startup.
- **Sort:** a **Sort** dropdown in the library header (left of **Random
  game**) switches between **Release order** (default), **Game type**,
  **Favorites first** and **Last played**. Game type order is mainline
  (TH1–TH20 and Touhou 6 New Classic), fighting (TH7.5, TH10.5, TH12.3,
  TH13.5, TH14.5, TH15.5, TH17.5), spinoff (TH9.5, TH12.5, TH12.8, TH14.3,
  TH16.5, TH18.5), then fangame (only custom games set to Fangame). Release
  order stays inside each group. **Favorites first** puts
  favorite games first; **Last played** puts recently launched games first
  (games never played go last). The choice applies to Grid, Split view and
  Carousel, combines with search, filters and hidden games, and is saved in
  `ui_settings.json` as `library_sort` (`release`, `category`, `favorites` or
  `recent`).
- **Game type headings:** with **Sort: Game type**, Grid and Split view show
  **Mainline**, **Fighting**, **Spinoff** and **Fangame** headings above each
  group, and each group starts on a new grid row. Split details and Carousel
  show the game type label above the action buttons instead. **Show group
  headings (Game type sort)** in General settings turns the headings off;
  **Show game type labels in game details** hides the type label instead.
  Arrow-key navigation in Grid follows the visible rows and headings.
- **Filters:** a filter bar below the library header has type chips (**All**,
  **Mainline**, **Fighting**, **Spinoff**, **Fangame**), a **Ready to play**
  chip (only games with a game file set), a **Favorites** chip, a **Not played
  yet** chip (only games with no saved launch time) and a **Hide completed**
  chip (hides games whose clears tracker is full, for example `Clears 20/20`).
  Filters combine with each other, with search and with hidden-game settings,
  and are saved in `ui_settings.json` as `library_type_filter` (`all`,
  `mainline`, `fighting`, `spinoff`, `fangame`), `library_only_installed`,
  `library_favorites_only`, `library_not_played_only` and
  `library_hide_completed`.
- **Favorites:** a star button appears on a card when hovered and stays
  visible on favorite cards. Split details, Carousel and each game's settings
  dialog have a favorite button too. On the Game Library tab, `Ctrl+D` or the
  controller favorite button toggles the favorite on the selected game.
  Favorites are saved in `ui_settings.json` under `favorites` as a list of game
  keys (built-in keys such as `th6`, custom keys such as `custom-<id>`).
  Removing a custom game also removes its favorite and last-played entries.
- **Last played:** a game's launch time is saved in `ui_settings.json` under
  `last_played` (game key to Unix seconds) after the game process starts.
  **Sort: Last played** uses these times. Split view details show
  `Last played: ...` (for example `Just now`, `5 min ago`, `2 h ago`,
  `3 days ago`, or a date after a week), or `Never` before the first launch.
  **Show last played in game details** in General settings hides this line.
- **More General settings:** **Show clear counters on cards**
  (`show_clear_badges`, default on) hides the `Clears x/y` pill on cards.
  **Show group headings (Game type sort)** (`show_group_headings`, default on)
  turns the headings off and packs the groups without heading space.
  **Show game type labels in game details** (`show_game_type_labels`, default
  on) hides the type label in Split details and Carousel. **Show last played
  in game details** (`show_last_played`, default on) hides the last-played
  line. **Confirm before stopping a game** (`confirm_stop_game`, default off)
  shows a dialog before the **Stop** button closes the running game.
- **Settings handling:** `hide_library_view_button` still hides the grid-view
  toggle as in upstream; the eye toggle is separate.
- **Custom games:** the `+ Add game` button in the library header opens a form
  for a name, a game type, a cover image (PNG, JPG, WebP, BMP or GIF) and a
  game `.exe`. The **Game type** dropdown offers Mainline, Fighting, Spinoff
  and Fangame (the default). Custom games are saved in
  `%APPDATA%\mukyulauncher\custom_games.json` with a `category` field
  (`mainline`, `fighting`, `spinoff` or `fangame`; old entries without it
  load as Fangame), the cover is copied to
  `%APPDATA%\mukyulauncher\custom_covers\`, and the `.exe` is kept in
  `games_config.json` under the key `custom-<id>`. A custom game behaves like
  a normal card (launch, thprac, hide, favorite, clear-free) and its settings
  dialog has a **Game type** dropdown, **Change cover art…** and **Remove
  custom game**. Changing the type updates the filter groups, headings and
  sort order at once.
- **No playtime tracking:** the launcher does not count or show playtime; the
  games keep their own play time. The "Now Playing" bar only shows the title
  and the Stop button.
- **Random game:** the `Random game` button in the library header (or `F5`)
  picks a random shown non-hidden game. A dialog shows the game with
  **Launch**, **Roll again** and **Close**. "Roll again" avoids repeating the
  same game when more than one game is shown. Hidden games are never picked,
  even when the eye button shows hidden cards. The pick follows the search
  filter. Launch asks for a game file when the game has none set. This only
  picks the game, not the shot type.
- **Random shot type:** open a game's settings dialog and press **Random shot
  type** (shown for games with shot types, including PC-98 games and Touhou 6
  New Classic) to roll a shot type for that game. The dialog shows the game and
  shot type with **Launch**, **Roll again** and **Close**. "Roll again" keeps the
  same game and avoids repeating the same shot when the game has more than one.
  Launch closes the settings dialog first; if the game has no game file set, it
  asks for one.
- **Open game folder:** the settings dialog of a game with a game file set has
  an **Open game folder** button that opens the folder of its `.exe` (or ROM)
  in the system file manager.
- **Keyboard shortcuts:** `Ctrl+1` to `Ctrl+5` switch tabs, `Ctrl+F` focuses
  the Game Library search box, `Ctrl+D` toggles a favorite on the selected Game
  Library game, `F5` opens **Random game**, and `Esc` closes open dialogs
  (already present). Arrow keys move menu, dialog, library, music, Print Works
  and Clears cell selections, and Enter/Space confirms the selection. Shortcuts
  are handled in the root key handler in `ui/app.slint`.

### Stats tab

A new **Stats** tab (fifth tab, after Clears) giving a read-only overview of the
clear tracker:

- **Summary cards:** overall progress percentage and bar, games complete,
  games started, and count of custom (non-clear) note cells.
- **Clear terms breakdown:** every recognised term with its current cell count,
  using the same accent/gold colour language as the Clears cells.
- **Per-game progress:** every shown game with cleared/total counts, a progress
  bar (green when complete) and a Complete / In progress / Not started label.
  Games hidden in the library settings are left out.
- Updates live after edits on the Clears tab and refreshes when the tab is
  opened. The tab is keyboard/click accessible; shoulder-button tab navigation
  was extended to reach it.

### Documentation

- This `CONTRIBUTING.md` was rewritten for the fork to link upstream, disclose
  what the fork adds, document the low-memory build workaround, and keep the
  upstream PR template and AI-disclosure guidance.
- The README, update links, packaging defaults and file version were updated for
  the MysticEnvixity fork and version 2.0.5.
- `.github/screenshots/settings-general.jpg` shows the General settings page,
  including the thprac switches and the scrollbar.

### Where things live

| Area | Files |
| --- | --- |
| Game tables, clear terms and aliases, save file, term counts (`onecc.json`) | `src/onecc.rs` |
| Music game dropdown and unassigned-game message | `src/app/music_ui.rs` |
| Tracker UI logic, filters, search, keyboard selection, stats publishing (`onecc_ui.rs`) | `src/app/onecc_ui.rs` |
| Score file reader for the Clears tab import (TH6–TH20 score files) | `src/scorefile.rs` |
| thprac path setting, auto-inject, manual attach watcher, retry (`thprac.json`) | `src/thprac.rs` |
| thprac settings rows, switches and General scrollbar | `ui/settings.slint`, `src/app/mod.rs` |
| thprac attach call, watcher start and error recovery flow | `src/app/games_ui.rs` |
| native task dialog, window raise helpers and Common Controls v6 manifest | `src/platform.rs`, `build.rs`, `packaging/windows/app.manifest` |
| `auto_inject_thprac`, `close_after_thprac` and `thprac_error_in_launcher` settings (`ui_settings.json`) | `src/theme.rs` |
| Windows smoke, release verification and release refresh scripts | `scripts/smoke_windows.ps1`, `scripts/verify_release.ps1`, `scripts/release_refresh.ps1` |
| Clears page markup, cells and toolbar | `ui/onecc.slint` |
| Stats tab markup and models | `ui/stats.slint` |
| Library view, sort, filters, favorites, last played, display and stop-confirm settings (`ui_settings.json`) | `src/theme.rs` |
| Library filtering, search, sorting, headings, favorites, hiding, clear counters, Unhide all, custom game types | `src/app/games_ui.rs`, `ui/games.slint`, `src/games.rs` |
| Tab labels, pages, tab refresh hooks | `ui/app.slint`, `src/app/mod.rs` |
| Controller tab limits | `src/app/controller.rs` |

## Building and testing

See the [README](README.md) for prerequisites (Rust 1.92+, CMake, MSVC build
tools on Windows or the Linux development packages, PDFium, SDL and the helper
scripts).

- Quick type/Slint check while iterating: `cargo check --bin mukyulauncher`
- Debug build: `cargo build`
- Tests: `cargo test`
- Stage build smoke check: `powershell -File scripts/smoke_windows.ps1 -AppDir build\stage -Arch x64`
- Release check: `powershell -File scripts/verify_release.ps1 -Tag v2.0.5 -Repo MysticEnvixity/mukyu-launcher`
- Refresh a release from a build run: set `GH_TOKEN`, then run
  `powershell -File scripts/release_refresh.ps1 -RunId <run id> -Tag v2.0.5 -Repo MysticEnvixity/mukyu-launcher`
  (add `-ReleaseBodyFile <file>` to replace the release notes). It downloads the
  build artifacts, replaces `x64/` and `x86/` (keeping `README.txt` and
  `DISCLOSURE.md`), commits and pushes, moves the tag, replaces the three Setup
  assets, and calls `verify_release.ps1`.

### Low-memory machines

A normal debug build of this Slint app can exhaust RAM on a 4 GB machine and stop
with `LLVM ERROR: out of memory`. That is the Rust compiler running out of memory,
not a problem with the code. Build the final binary without debug info and limit
parallel jobs:

```powershell
$env:CARGO_BUILD_JOBS = "2"
cargo rustc --bin mukyulauncher -- -C debuginfo=0
```

For tests:

```powershell
$env:CARGO_BUILD_JOBS = "2"
$env:CARGO_PROFILE_TEST_DEBUG = "0"
cargo test
```

Batch related edits before rebuilding - the final crate compile is the slow part.
On Windows, make sure CMake is on `PATH` before building (for example
`C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin`).

## Pull requests

Keep each pull request focused on one topic and say what changed and how you
tested it (platform, steps, anything you could not test). AI-assisted
contributions are welcome as long as they are disclosed - see
[DISCLOSURE.md](DISCLOSURE.md).

If a change is a general improvement to the original launcher rather than a
fork-specific addition, consider sending it to
[Lyrilika/mukyu-launcher](https://github.com/Lyrilika/mukyu-launcher) as a
separate PR instead of (or in addition to) this fork, so upstream users can
benefit too. Please keep fork-only features out of upstream PRs unless upstream
asks for them.

Copy the format below into your pull request description. Check the items that apply.

```markdown
### What

<!-- Describe what changed and why. -->

### Tested

<!-- List what you tested and on which platform (Linux or Windows). Include other relevant information
For packaging changes, say whether you tried the AppImage or Windows installer.
Mention anything you could not test. -->

### Checklist

- [ ] I started from `main` and confirmed this PR covers work outside the scope of every other open PR.
- [ ] This pull request covers one topic.
- [ ] For new dependencies or bundled assets, I noted the source and license.
- [ ] Related issue: <!-- Write Fixes #123 if this closes an issue. Otherwise link it or write None. -->
- [ ] Depends on: <!-- List any prerequisite pull requests, or write None. -->
- [ ] AI-assisted
```

## License

By contributing, you agree that your contributions are licensed under the same
license as the project: AGPL-3.0-or-later. Third-party code, libraries and artwork
retain their own copyrights and licenses; see
[tools/licenses/THIRD_PARTY_NOTICES.txt](tools/licenses/THIRD_PARTY_NOTICES.txt).
