<p align="center">
  <img src="assets/icons/hicolor/scalable/apps/mukyulauncher.png" alt="Mukyu Launcher icon" width="128" height="128">
</p>

<h1 align="center">Mukyu Launcher 2.0.5</h1>

<p align="center">
  <b>Community fork maintained by <a href="https://github.com/MysticEnvixity">MysticEnvixity</a></b>
</p>

<h2 align="center">⚠️ THIS PROJECT WAS MADE WITH AI ⚠️</h2>

<p align="center">
  <b>AI tools (Freebuff) wrote the code, docs and builds for this fork. See the <a href="DISCLOSURE.md">AI disclosure</a>.</b>
</p>

<p align="center">
  <a href="../../releases/latest"><img alt="Latest release" src="https://badgen.net/github/release/MysticEnvixity/mukyu-launcher/latest?label=release&amp;labelColor=30262e&amp;color=963f89"></a>
  <img alt="Platforms" src="https://badgen.net/badge/platform/Windows%20x64%20%7C%20x86%20%7C%20arm64/594b61?labelColor=30262e">
</p>

<p align="center">
  <b>A multi-purpose Touhou launcher for Windows (x64, x86 and arm64). Linux is build-from-source only.</b>
</p>

Mukyu Launcher brings your Touhou collection and related media into one app: launch your games, listen to [Gensokyo Radio](https://gensokyoradio.net/) or the music from your own game files, and download and read official Touhou print works.


## Screenshots:

<table width="100%">
  <tr>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/clears-tracker.jpg"><img src=".github/screenshots/clears-tracker.jpg" alt="Clears tracker with next-clear suggestions, filters, import and export buttons and per-game clear tables" width="100%"></a>
      <br><b>Clears tracker</b>
    </td>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/stats.jpg"><img src=".github/screenshots/stats.jpg" alt="Stats tab showing overall progress, clear terms and per-game progress bars" width="100%"></a>
      <br><b>Stats tab</b>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/game-library.jpg"><img src=".github/screenshots/game-library.jpg" alt="Game library showing Touhou games, Random game, Add game and Search" width="100%"></a>
      <br><b>Game library</b>
    </td>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/game-music.jpg"><img src=".github/screenshots/game-music.jpg" alt="Game BGM player with album art, track list and English or Japanese titles" width="100%"></a>
      <br><b>Game soundtracks</b>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/gensokyo-radio.jpg"><img src=".github/screenshots/gensokyo-radio.jpg" alt="Gensokyo Radio player showing live song information and album art" width="100%"></a>
      <br><b>Gensokyo Radio</b>
    </td>
    <td width="50%" align="center" valign="top">
      <a href=".github/screenshots/printworks-library.jpg"><img src=".github/screenshots/printworks-library.jpg" alt="Print Works library with book covers, descriptions and reading controls" width="100%"></a>
      <br><b>Print Works library</b>
    </td>
  </tr>
  <tr>
    <td colspan="2" width="50%" align="center" valign="top">
      <a href=".github/screenshots/printworks-reader.jpg"><img src=".github/screenshots/printworks-reader.jpg" alt="Built-in fullscreen reader displaying Eastern and Little Nature Deity" width="100%"></a>
      <br><b>Built-in reader</b>
    </td>
  </tr>
  <tr>
    <td colspan="2" width="50%" align="center" valign="top">
      <a href=".github/screenshots/settings-general.jpg"><img src=".github/screenshots/settings-general.jpg" alt="General settings with the thprac section, Choose thprac and Clear buttons, auto-inject and close-after switches, and a scrollbar" width="100%"></a>
      <br><b>General settings</b>
    </td>
  </tr>
</table>

## Features

- **Game library** — Launch every mainline and spin-off game from one library. Wine, GE-Proton and DOSBox-X are handled for you, with per-game launch options. You can hide games, search the library, filter by game type (mainline, fighting, spinoff, fangame), **Ready to play** (games with a game file), **Favorites**, **Not played yet** or **Hide completed**, and sort by **Release order**, **Game type** (with group headings), **Favorites first** or **Last played**. Mark games as favorites with the star on cards or in game settings, or select a game and press `Ctrl+D`. Split view details show the game type and when you last played the game. Clear counters show on cards. Add your own games with a name, game type, cover art and `.exe`. **General settings** has switches to show or hide clear counters, group headings, game type labels and last played, and to ask before stopping a running game. A **Random game** button (or `F5`) rolls a random game, and each game's settings has **Random shot type** (including PC-98 games and Touhou 6 New Classic), a **Game type** choice for custom games, and **Open game folder**.
- **thprac** — Choose thprac once and attach it automatically when a game starts, or turn **Auto-inject thprac on launch** off and attach by hand. **Close launcher after thprac injects** closes the launcher once thprac is attached, with auto-inject on, with Steam games, or when you attach thprac by hand. If auto-inject fails, the **thprac error dialog** setting chooses **Over games** (default), which keeps the error visible over fullscreen games without taking focus, or **In launcher**, which shows the old dialog inside Mukyu Launcher. With **Over games**, the game stays fullscreen, the first click hits the button, and **Choose thprac…** lets you pick another thprac and retry.
- **Clears tracker** — Track clears for every built-in game, with custom notes, next-clear suggestions, filters, stats, export, and automatic saving. **Import score file…** and **Import all** fill `1CC` clears from Touhou score files from TH6 to TH20, including Touhou 18.5 `scoreth185.dat`. A tracker backup is saved before every import, and **Undo last import** restores the backup from the latest import as one undo step.
- **Keyboard shortcuts** — `Ctrl+1` to `Ctrl+5` switch tabs, `Ctrl+F` focuses the game search box, `Ctrl+D` toggles a favorite on the selected game, `F5` rolls a random game, `Esc` closes open dialogs, and the arrow keys move menu, dialog, library and Clears cell selections (Enter/Space confirms).
- **Music player** — Stream [Gensokyo Radio](https://gensokyoradio.net/) with live song info and album art, or play the soundtrack straight from your own game files, PC-98 included. The game dropdown lists every Touhou game; set a game's file in the Games tab to load its music. Favourites, shuffle and repeat.
- **Print Works** — Download official Touhou print works and read them in the built-in PDF reader.
- **Theming** — Dark/Light with a custom accent colour, optional system title bar, and a Software or OpenGL renderer. The General settings page scrolls and shows a scrollbar when needed.

## Notices

- Touhou Project is created by ZUN / Team Shanghai Alice. All related names and artwork belong to their respective owners.
- Mukyu Launcher is a community-made project. It is **not affiliated with, endorsed by, or sponsored by ZUN or Team Shanghai Alice**
- This fork is maintained by [MysticEnvixity](https://github.com/MysticEnvixity). The original project is [Lyrilika/mukyu-launcher](https://github.com/Lyrilika/mukyu-launcher).
- Mukyu Launcher does **not** distribute games or music files. You need your own copies of the games.
- Gensokyo Radio is an external service. Its availability and content are controlled by its operators.
- This project was made with AI. See the [AI disclosure](DISCLOSURE.md).

## Installation

### Download (Recommended)

Ready-to-run Windows builds for version 2.0.5 are on the [latest release](../../releases/latest) as Setup installers. The ready-to-run x64 and x86 builds are also in the [x64 folder](x64) and [x86 folder](x86) of this repository.

- **64-bit Windows (x64):** run `Mukyu_Launcher_Setup.exe` from the latest release.
- **64-bit Windows on ARM (arm64):** run `Mukyu_Launcher_Setup_arm64.exe` from the latest release.
- **32-bit Windows (x86):** run `Mukyu_Launcher_Setup_x86.exe` from the latest release.

The Setup files install the app with Start menu and desktop shortcut options and an uninstaller. If you use a folder copy instead, keep all files in the folder together. Do not move `MukyuLauncher.exe` away from the `assets` and `tools` folders.

**Testing:** This fork was tested on Windows 11 (64-bit). The 2.0.5 x64 build was started and opened the main window; the new library filters and settings were not clicked through by hand. The x64 build was tested with thprac auto-inject, manual attach, the close-after switch, failure recovery, the fullscreen error dialog and silent install/uninstall. The x86 build was tested for launch, thprac manual attach, close-after, the fullscreen error dialog, smoke checks and silent install/uninstall. The arm64 app build runs smoke checks in GitHub Actions on a Windows ARM64 runner; the arm64 installer is unpacked and checked in GitHub Actions but was not installed on an ARM64 machine. Linux builds were **not tested** for this fork; Linux is build-from-source only (see below).

### Build from source

> **Note:** Linux builds of this fork were not tested. The Linux steps below come from the original project.

**Linux** needs Rust 1.92+, CMake, a C compiler, and the development packages below. SDL uses the udev and libusb headers for controller discovery.

- Debian/Ubuntu — `libasound2-dev libfontconfig1-dev libxkbcommon-dev libwayland-dev libudev-dev libusb-1.0-0-dev`
- Alpine — `alsa-lib-dev fontconfig-dev libxkbcommon-dev wayland-dev eudev-dev libusb-dev`

```bash
./scripts/install_thtk.sh
./scripts/install_pc98_music.sh
./scripts/install_umu.sh   # only needed for Proton (64-bit glibc)
```

Get PDFium for your system:

| System | Command |
|---|---|
| x86_64 | `./scripts/fetch_pdfium.sh linux lib` |
| aarch64 | `./scripts/fetch_pdfium.sh linux lib arm64` |
| i686 | `./scripts/fetch_pdfium.sh linux lib x86` |
| armhf | `./scripts/fetch_pdfium.sh linux lib arm` |
| x86_64 musl | `./scripts/fetch_pdfium.sh linux-musl lib` |
| aarch64 musl | `./scripts/fetch_pdfium.sh linux-musl lib arm64` |
| i686 musl | `./scripts/fetch_pdfium.sh linux-musl lib x86` |

Then run it with `cargo run --release`, or build an AppImage with
`bash packaging/appimage/build_appimage.sh`. AppImage packaging also needs `patchelf`,
`pkg-config` (or `pkgconf`), and the X11 keyboard runtime (`libxkbcommon-x11-0` on
Debian/Ubuntu or `libxkbcommon-x11` on Alpine).

**Windows** needs Rust 1.92+, CMake, and the MSVC build tools.

```powershell
packaging/windows/build_windows_tools.ps1
cargo build --release
packaging/windows/stage.ps1 -Tools .
```

Before staging, get PDFium: 

| System | Command |
|---|---|
| x64 | `bash scripts/fetch_pdfium.sh windows build/pdfium` |
| ARM64 | `bash scripts/fetch_pdfium.sh windows build/pdfium arm64` |
| x86 (32-bit) | `bash scripts/fetch_pdfium.sh windows build/pdfium x86` |

Then compile `packaging/windows/installer.iss` with Inno Setup.

### Windows release checks

- `scripts/smoke_windows.ps1 -AppDir <stage> -Arch <x64|x86|arm64>` checks the PE machine type, file and product version, `--version` and `--bgm-report`.
- `scripts/verify_release.ps1 -Tag v2.0.5` downloads the three Setup files, checks SHA-256, unpacks them with innoextract 1.13, checks README/DISCLOSURE bytes, and runs silent install/uninstall tests for x64 and x86.
- `scripts/release_refresh.ps1 -RunId <id> -Tag v2.0.5` refreshes the `x64` and `x86` folders, moves the tag, replaces the release Setup files, and runs `verify_release.ps1`. Set `GH_TOKEN` first.

## License and third-party notices

Mukyu Launcher's original code is licensed under the **GNU Affero General Public
License, version 3 or any later version (AGPL-3.0-or-later)**.
Third-party code, libraries and artwork retain their own copyrights and licenses.

See [third-party notices](tools/licenses/THIRD_PARTY_NOTICES.txt) for credits,
license locations and upstream projects.

## Acknowledgements

Mukyu Launcher builds on the work of open-source projects and services, such as:

- [Slint](https://slint.dev)
- [Symphonia](https://github.com/pdeljanov/Symphonia)
- [PDFium](https://pdfium.googlesource.com/pdfium/)
- [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher)
- [thtk](https://github.com/thpatch/thtk)
- [98fmplayer](https://github.com/myon98/98fmplayer)
- [libx86emu](https://github.com/wfeldt/libx86emu)
- [135tk](https://github.com/brliron/135tk)
- [foo_thbgm](https://github.com/nyfair/foo_thbgm)
- [DOSBox-X](https://dosbox-x.com/)

## Issues and discussions

- Use [Issues](https://github.com/MysticEnvixity/mukyu-launcher/issues) to report bugs. Include your operating system, launcher version, and steps to reproduce the problem when you can. For a game-specific issue, include the Touhou title and runner you used.
- Use [Discussions](https://github.com/MysticEnvixity/mukyu-launcher/discussions) for questions, ideas, and feedback. A discussion is a good place to start if you are planning a larger change.

## Contributions

If you'd like to contribute, see the [contribution guide](CONTRIBUTING.md)
