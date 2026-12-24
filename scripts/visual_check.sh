#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: scripts/visual_check.sh [base-ref]"
    echo "Builds base-ref (default: HEAD) and the working tree, screenshots every screen of both on a hidden"
    echo "display and checks that they match pixel for pixel."
    echo "Environment: RENDERERS (default: \"femtovg software\"), ONLY (space-separated scenario names),"
    echo "MUKYU_VISUAL_DIR (work folder, default: ~/.cache/mukyu-visual), CARGO_TARGET_DIR."
}
case "${1:-}" in -h|--help) usage; exit 0 ;; esac

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BASE_REF="${1:-HEAD}"
WORK="${MUKYU_VISUAL_DIR:-$HOME/.cache/mukyu-visual}"
TARGET="${CARGO_TARGET_DIR:-$WORK/target}"
RENDERERS="${RENDERERS:-femtovg software}"
ONLY="${ONLY:-}"

case "$WORK$TARGET" in *" "*) echo "MUKYU_VISUAL_DIR and CARGO_TARGET_DIR must not contain spaces (the SDL3 build fails on them)." >&2; exit 1 ;; esac
command -v kwin_wayland >/dev/null || { echo "kwin_wayland is required for the hidden display (Arch: pacman -S kwin)." >&2; exit 1; }
git -C "$ROOT" rev-parse --verify --quiet "$BASE_REF^{commit}" >/dev/null || { echo "Unknown git ref: $BASE_REF" >&2; exit 1; }

mkdir -p "$WORK"
rm -rf "$WORK/base" "$WORK/shots" "$WORK"/run.*
mkdir -p "$WORK/base" "$WORK/shots" "$WORK/exes"

echo "== Building $BASE_REF"
git -C "$ROOT" archive "$BASE_REF" | tar -x -C "$WORK/base"
(cd "$WORK/base" && CARGO_TARGET_DIR="$TARGET" cargo build --release --locked --quiet)
cp "$TARGET/release/mukyulauncher" "$WORK/bin-base"

echo "== Building the working tree"
(cd "$ROOT" && CARGO_TARGET_DIR="$TARGET" cargo build --release --locked --quiet)
cp "$TARGET/release/mukyulauncher" "$WORK/bin-current"

SOCKET="mukyu-visual-$$"
env -u DISPLAY WAYLAND_DISPLAY= QT_QPA_PLATFORM=offscreen \
    kwin_wayland --virtual --no-lockscreen --width 1600 --height 1000 --socket "$SOCKET" >"$WORK/kwin.log" 2>&1 &
KWIN=$!
cleanup() {
    kill "$KWIN" 2>/dev/null || true
    rm -rf "$WORK"/run.*
}
trap cleanup EXIT
for _ in $(seq 50); do
    [ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$SOCKET" ] && break
    sleep 0.2
done
[ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$SOCKET" ] || { echo "The hidden display did not start, see $WORK/kwin.log" >&2; exit 1; }

ISOLATE=()
if unshare -rn true 2>/dev/null; then
    ISOLATE=(unshare -rn)
else
    echo "Note: user namespaces are unavailable, so screens run with network access and may differ between runs."
fi

GAMES_CONFIG="{"
for key in th6 th7 th8 th10 th12 th15 th17; do
    touch "$WORK/exes/$key.exe"
    GAMES_CONFIG+="\"$key\":\"$WORK/exes/$key.exe\","
done
GAMES_CONFIG="${GAMES_CONFIG%,}}"

DARK='{"mode":"dark"}'
SPLIT='{"mode":"dark","library_view":"split"}'
CAROUSEL='{"mode":"dark","library_view":"carousel"}'
SCENARIOS=(
    "grid|$DARK|tab:0"
    "split|$SPLIT|tab:0"
    "carousel|$CAROUSEL|tab:0"
    "music|$DARK|tab:1"
    "print|$DARK|tab:2"
    "settings|$DARK|settings-page:2"
    "about|$DARK|about"
    "game-settings|$DARK|game-settings:5"
    "light|{\"mode\":\"light\"}|tab:0"
    "running-grid|$DARK|running:th6"
    "running-unset|$DARK|running:th1"
    "running-split|$SPLIT|running:th6"
    "running-carousel|$CAROUSEL|running:th6"
    "hover-unset|$DARK|hover:145/260"
    "hover-set|$DARK|hover:392/550"
    "hover-cog|$DARK|hover:214/196"
    "hover-split|$SPLIT|hover:300/300"
    "split-to-grid|$SPLIT|library:grid"
    "grid-to-split|$DARK|library:split"
    "grid-to-carousel|$DARK|library:carousel"
)

has_hook() {
    grep -q "\"$2\" =>" "$1/src/app/mod.rs"
}

shot() {
    local bin=$1 root=$2 out=$3 ui=$4 hooks=$5 backend=$6
    local home
    home="$(mktemp -d "$WORK/run.XXXX")"
    mkdir -p "$home/config/mukyulauncher" "$home/data" "$home/cache"
    printf '%s' "$ui" >"$home/config/mukyulauncher/ui_settings.json"
    printf '%s' "$GAMES_CONFIG" >"$home/config/mukyulauncher/games_config.json"
    env -u DISPLAY WAYLAND_DISPLAY="$SOCKET" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" \
        XDG_CACHE_HOME="$home/cache" MUKYU_ROOT="$root" MUKYU_ALLOW_MULTIPLE=1 SLINT_BACKEND="winit-$backend" \
        MUKYU_DEBUG="$hooks,snapshot:6500@$out" "${ISOLATE[@]}" "$bin" >"$home/out.log" 2>&1 &
    local pid=$!
    sleep 8
    kill -9 "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    rm -rf "$home"
}

compare() {
    python3 -I - "$@" <<'EOF' 2>/dev/null || echo "DIFFERENT: the screenshots could not be compared"
import sys
from PIL import Image, ImageChops
base, current, *repeats = (Image.open(p).convert("RGB") for p in sys.argv[1:])
if base.size != current.size:
    print(f"DIFFERENT: size {base.size} vs {current.size}")
    sys.exit()
def changed(a, b):
    return ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v else 0)
animated = Image.new("L", base.size, 0)
for repeat in repeats:
    if repeat.size == base.size:
        animated = ImageChops.lighter(animated, changed(base, repeat))
real = ImageChops.subtract(changed(base, current), animated)
count = sum(1 for v in real.getdata() if v)
moving = sum(1 for v in animated.getdata() if v)
if count:
    print(f"DIFFERENT: {count} pixels differ in area {real.getbbox()}")
else:
    print(f"identical apart from {moving} animated pixels that also change between runs of the same build")
EOF
}

FAILED=0
CHECKED=0
SKIPPED=0
for backend in $RENDERERS; do
    echo "== Screens ($backend renderer)"
    mkdir -p "$WORK/shots/$backend"
    for scenario in "${SCENARIOS[@]}"; do
        IFS='|' read -r name ui hooks <<<"$scenario"
        if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then
            continue
        fi
        hook="${hooks%%:*}"
        if ! has_hook "$WORK/base" "$hook" || ! has_hook "$ROOT" "$hook"; then
            printf '  %-18s skipped (%s has no "%s" debug hook)\n' "$name" "$BASE_REF" "$hook"
            SKIPPED=$((SKIPPED + 1))
            continue
        fi
        base_png="$WORK/shots/$backend/$name-base.png"
        current_png="$WORK/shots/$backend/$name-current.png"
        shot "$WORK/bin-base" "$WORK/base" "$base_png" "$ui" "$hooks" "$backend"
        shot "$WORK/bin-current" "$ROOT" "$current_png" "$ui" "$hooks" "$backend"
        CHECKED=$((CHECKED + 1))
        if [ ! -s "$base_png" ] || [ ! -s "$current_png" ]; then
            printf '  %-18s FAILED: no screenshot was taken\n' "$name"
            FAILED=$((FAILED + 1))
        elif cmp -s "$base_png" "$current_png"; then
            printf '  %-18s identical\n' "$name"
        else
            repeats=()
            for n in 1 2 3; do
                shot "$WORK/bin-base" "$WORK/base" "$WORK/shots/$backend/$name-base-$n.png" "$ui" "$hooks" "$backend"
                repeats+=("$WORK/shots/$backend/$name-base-$n.png")
            done
            result="$(compare "$base_png" "$current_png" "${repeats[@]}")"
            printf '  %-18s %s\n' "$name" "$result"
            [[ "$result" == identical* ]] || FAILED=$((FAILED + 1))
        fi
    done
done

echo "== $CHECKED screens checked, $FAILED different, $SKIPPED skipped. Screenshots: $WORK/shots"
[ "$FAILED" -eq 0 ]
