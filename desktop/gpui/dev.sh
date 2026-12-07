#!/bin/sh
# Rebuild and relaunch only the Hibi GPUI dev bundle on macOS.
set -eu

if [ "$#" -eq 0 ]; then set -- "$PWD"; fi
cd "$(dirname "$0")"
cargo build --locked --target-dir target

if [ "$(uname -s)" != Darwin ]; then
    exec ./target/debug/hibiscus-gpui "$@"
fi

bundle=${HIBI_DEV_BUNDLE:-"$PWD/target/Hibi-Workspace.app"}
case "$bundle" in
    /*.app) ;;
    *) echo "HIBI_DEV_BUNDLE must be an absolute .app path." >&2; exit 1 ;;
esac
executable="$bundle/Contents/MacOS/HibiWorkspace"

# Only stop the process for this exact development bundle.
running_pid() {
    for pid in $(pgrep -x HibiWorkspace || true); do
        if [ "$(ps -p "$pid" -o comm=)" = "$executable" ]; then
            printf '%s\n' "$pid"
            return 0
        fi
    done
    return 1
}
if pid=$(running_pid); then
    kill -TERM "$pid"
    for attempt in 1 2 3 4 5; do
        if ! kill -0 "$pid" 2>/dev/null; then break; fi
        sleep 0.3
    done
    if kill -0 "$pid" 2>/dev/null; then
        echo "The old Hibi preview is still running." >&2
        exit 1
    fi
fi

mkdir -p "$bundle/Contents/MacOS"
cp ./target/debug/hibiscus-gpui "$executable"
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Hibi Workspace</string>
<key>CFBundleDisplayName</key><string>Hibi Workspace</string>
<key>CFBundleIdentifier</key><string>dev.hibiscus.hibi-workspace</string>
<key>CFBundleExecutable</key><string>HibiWorkspace</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST

if [ -n "${HIBISCUS_HOME:-}" ]; then
    open -n --env "HIBISCUS_HOME=$HIBISCUS_HOME" "$bundle" --args "$@"
else
    open -n "$bundle" --args "$@"
fi
