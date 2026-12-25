#!/usr/bin/env bash
set -euo pipefail
TAG="${1:?release tag, e.g. v2.0.5}"
REPO="${2:-MysticEnvixity/mukyu-launcher}"
BASE="https://github.com/$REPO/releases/download/$TAG"

setup() {
    printf '[Setup](%s/%s)' "$BASE" "$1"
}

cat <<EOF
## Packages

This fork provides Windows installers only. Each installer is for one architecture.

| Build Type | Installer | Notes |
|---|---|---|
| x64 | $(setup Mukyu_Launcher_Setup.exe) | 64-bit Windows 10 version 1607 or newer |
| arm64 | $(setup Mukyu_Launcher_Setup_arm64.exe) | Windows 10 version 1709 or newer |
| x86 | $(setup Mukyu_Launcher_Setup_x86.exe) | 32-bit Windows 10 version 1607 or newer |

## Testing status

- The fork was tested on Windows 11 (64-bit): the x64 build for the renderer, thprac switches, manual attach, failure recovery and the fullscreen error dialog, General scrollbar and silent install/uninstall; the x86 build for launch, manual attach, close-after, the fullscreen error dialog, smoke checks and silent install/uninstall.
- The Windows arm64 app build runs smoke checks in GitHub Actions on a Windows ARM64 runner; the arm64 installer is unpacked and checked in GitHub Actions but was not installed on an ARM64 machine.
- Linux builds were not tested for this fork and are not in the release files. To run it on Linux, build it from source: see the [README](https://github.com/$REPO#readme).
EOF
