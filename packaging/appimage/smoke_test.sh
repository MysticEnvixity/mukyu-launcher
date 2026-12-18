#!/usr/bin/env bash
set -euo pipefail

artifact="$(realpath -- "${1:?Pass an AppImage or an unpacked AppDir}")"
scratch="$(mktemp -d)"
launcher=""
x_server=""
cleanup() {
    if [ -n "$launcher" ]; then
        kill -KILL "$launcher" 2>/dev/null || true
        wait "$launcher" 2>/dev/null || true
    fi
    if [ -n "$x_server" ]; then
        kill -KILL "$x_server" 2>/dev/null || true
        wait "$x_server" 2>/dev/null || true
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT

export HOME="$scratch/home" LC_ALL=C
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
export XDG_CACHE_HOME="$HOME/.cache" XDG_RUNTIME_DIR="$scratch/runtime"
mkdir -p "$HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
unset WAYLAND_DISPLAY WAYLAND_SOCKET

if [ -d "$artifact" ]; then
    export APPDIR="$artifact"
else
    packaged="$scratch/$(basename -- "$artifact")"
    install -m 755 -- "$artifact" "$packaged"
    (cd "$scratch" && "$packaged" --appimage-extract >/dev/null)
    export APPDIR="$scratch/squashfs-root" APPIMAGE="$packaged"
fi

desktop-file-validate "$APPDIR/mukyulauncher.desktop"
appstreamcli validate --no-net "$APPDIR/usr/share/metainfo/io.github.lyrilika.mukyu_launcher.metainfo.xml"

for library in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    if [ ! -s "$APPDIR/usr/lib/$library" ]; then
        echo "Missing packaged library: $library" >&2
        exit 1
    fi
done

log="$scratch/startup.log"
for helper in thtk/bin/thdat pc98/bin/pmd_render pc98/bin/mdt_render; do
    status=0
    timeout --kill-after=2 5 "$APPDIR/usr/share/mukyulauncher/tools/$helper" >"$log" 2>&1 || status=$?
    if [ "$status" -ge 124 ] || ! grep -iq '^usage:' "$log"; then
        echo "Packaged helper did not start: $helper (exit $status)" >&2
        cat "$log" >&2
        exit 1
    fi
done

Xvfb -displayfd 3 -screen 0 800x600x24 -nolisten tcp 3>"$scratch/display" >"$scratch/xvfb.log" 2>&1 &
x_server=$!
for _ in {1..50}; do
    if [ -s "$scratch/display" ] || ! kill -0 "$x_server" 2>/dev/null; then break; fi
    sleep 0.1
done
if [ ! -s "$scratch/display" ]; then
    echo "Could not start the virtual X11 display" >&2
    cat "$scratch/xvfb.log" >&2
    exit 1
fi
export DISPLAY=":$(<"$scratch/display")"

"$APPDIR/AppRun" >"$log" 2>&1 &
launcher=$!
sleep 10
for attempt in {1..20}; do
    if ! kill -0 "$launcher" 2>/dev/null; then
        echo "Launcher exited before opening a window" >&2
        cat "$log" >&2
        exit 1
    fi
    if timeout 5 xdotool search --onlyvisible --name '^Mukyu Launcher$' >/dev/null 2>&1; then
        echo "Launcher opened a window offline and all three bundled helpers started."
        exit 0
    fi
    sleep 1
done

echo "Launcher did not open a visible window" >&2
cat "$log" >&2
exit 1
