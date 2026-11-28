#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1)}"
ARCH_NAME="$(uname -m)"
case "$ARCH_NAME" in
  x86_64|amd64) APPIMAGE_ARCH="x86_64" ;;
  aarch64|arm64) APPIMAGE_ARCH="aarch64" ;;
  *)
    echo "Unsupported architecture for AppImage: ${ARCH_NAME}" >&2
    exit 1
    ;;
esac

DIST_DIR="${ROOT_DIR}/dist"
APPDIR="${ROOT_DIR}/AppDir"
BIN_PATH="${ROOT_DIR}/target/release/lightlab"
OUT_APPIMAGE="${DIST_DIR}/LightLab-${VERSION}-${APPIMAGE_ARCH}.AppImage"
TOOL_CACHE="/tmp/appimagetool-${APPIMAGE_ARCH}.AppImage"

if [ ! -f "${ROOT_DIR}/assets/lightlab.png" ] || [ "${ROOT_DIR}/assets/lightlab.svg" -nt "${ROOT_DIR}/assets/lightlab.png" ]; then
  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 256 -h 256 "${ROOT_DIR}/assets/lightlab.svg" -o "${ROOT_DIR}/assets/lightlab.png"
  fi
fi

cargo build --release --manifest-path "${ROOT_DIR}/Cargo.toml"

rm -rf "$APPDIR"
mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps" \
  "${APPDIR}/usr/share/icons/hicolor/scalable/apps" \
  "$DIST_DIR"

install -m 755 "$BIN_PATH" "${APPDIR}/usr/bin/lightlab"
install -m 755 "${ROOT_DIR}/packaging/AppRun" "${APPDIR}/AppRun"
install -m 644 "${ROOT_DIR}/packaging/lightlab.desktop" "${APPDIR}/lightlab.desktop"
install -m 644 "${ROOT_DIR}/packaging/lightlab.desktop" "${APPDIR}/usr/share/applications/lightlab.desktop"
install -m 644 "${ROOT_DIR}/assets/lightlab.png" "${APPDIR}/lightlab.png"
ln -sf "lightlab.png" "${APPDIR}/.DirIcon"
install -m 644 "${ROOT_DIR}/assets/lightlab.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/lightlab.png"
install -m 644 "${ROOT_DIR}/assets/lightlab.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/lightlab.svg"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "${APPDIR}/lightlab.desktop"
fi

if ! command -v appimagetool >/dev/null 2>&1 && [ ! -x "$TOOL_CACHE" ]; then
  echo "Downloading appimagetool-${APPIMAGE_ARCH}.AppImage..."
  curl -fsSL --retry 4 --retry-delay 1 -o "$TOOL_CACHE" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${APPIMAGE_ARCH}.AppImage"
  chmod +x "$TOOL_CACHE"
fi

TOOL_BIN="$(command -v appimagetool || echo "$TOOL_CACHE")"
ARCH="${APPIMAGE_ARCH}" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL_BIN" "$APPDIR" "$OUT_APPIMAGE"
chmod +x "$OUT_APPIMAGE"
rm -rf "$APPDIR"
echo "Built AppImage: $OUT_APPIMAGE"
