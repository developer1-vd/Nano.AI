#!/usr/bin/env bash
# Build Nano.AI-<version>-<arch>.AppImage.
#
#   packaging/appimage/build.sh [VERSION]
#
# Build on an older distro (CI uses ubuntu-22.04) so the AppImage runs on newer ones: the app only
# links against glibc; the window, GL and audio libraries are loaded from the user's system at runtime.
set -euo pipefail
cd "$(dirname "$0")/../.."

ID=io.github.developer1_vd.NanoAI
ARCH="${ARCH:-$(uname -m)}"
VERSION="${1:-$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)}"
OUT="target/appimage"
APPDIR="$OUT/NanoAI.AppDir"

cargo build --release --locked
rm -rf "${APPDIR:?}"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/scalable/apps" "$APPDIR/usr/share/metainfo"

install -m755 target/release/nano-ai "$APPDIR/usr/bin/nano-ai"
strip "$APPDIR/usr/bin/nano-ai" 2>/dev/null || true
install -m644 "packaging/linux/$ID.desktop" "$APPDIR/usr/share/applications/$ID.desktop"
install -m644 "packaging/linux/$ID.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/$ID.svg"
install -m644 "packaging/linux/$ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$ID.metainfo.xml"
# top-level copies the AppImage format expects
cp "packaging/linux/$ID.desktop" "packaging/linux/$ID.svg" "$APPDIR/"
ln -s "$ID.svg" "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/nano-ai" "$@"
RUN
chmod +x "$APPDIR/AppRun"

TOOL="$(command -v appimagetool || true)"
if [ -z "$TOOL" ]; then
  TOOL="$OUT/appimagetool"
  if [ ! -x "$TOOL" ]; then
    curl -fsSL "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage" -o "$TOOL"
    chmod +x "$TOOL"
  fi
fi

FILE="$OUT/Nano.AI-$VERSION-$ARCH.AppImage"
# --appimage-extract-and-run: works without FUSE (containers, CI)
ARCH="$ARCH" "$TOOL" --appimage-extract-and-run "$APPDIR" "$FILE"
echo "Built $FILE"
