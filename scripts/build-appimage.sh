#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DESKTOP_DIR="${ROOT_DIR}/desktop-rs"
DIST_DIR="${ROOT_DIR}/dist-desktop"
APPDIR="${DIST_DIR}/AppDir"
OUT_APPIMAGE="${DIST_DIR}/mobile-rclone-x86_64.AppImage"

REBUILD_GO=0
for arg in "$@"; do
  case "$arg" in
    --rebuild-go) REBUILD_GO=1 ;;
  esac
done

echo "==> [1/4] Ensuring Go rclone FFI bridge (librclonebridge.so) is built..."
if [[ ! -f "${DESKTOP_DIR}/native/librclonebridge.so" || "${REBUILD_GO}" -eq 1 ]]; then
  "${ROOT_DIR}/scripts/build-desktop-go.sh"
fi

echo "==> [2/4] Building Rust release binary (mobile-rclone-desktop)..."
(cd "${DESKTOP_DIR}" && cargo build --release --bin mobile-rclone-desktop)

echo "==> [3/4] Assembling AppDir at ${APPDIR}..."
rm -rf "${APPDIR}"
mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/lib" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps"

cp "${DESKTOP_DIR}/target/release/mobile-rclone-desktop" "${APPDIR}/usr/bin/mobile-rclone-desktop"
chmod +x "${APPDIR}/usr/bin/mobile-rclone-desktop"
cp "${DESKTOP_DIR}/native/librclonebridge.so" "${APPDIR}/usr/lib/librclonebridge.so"
chmod 755 "${APPDIR}/usr/lib/librclonebridge.so"

cp "${DESKTOP_DIR}/assets/mobile-rclone.desktop" "${APPDIR}/mobile-rclone.desktop"
cp "${DESKTOP_DIR}/assets/mobile-rclone.desktop" "${APPDIR}/usr/share/applications/mobile-rclone.desktop"
cp "${DESKTOP_DIR}/assets/icon.png" "${APPDIR}/mobile-rclone.png"
cp "${DESKTOP_DIR}/assets/icon.png" "${APPDIR}/.DirIcon"
cp "${DESKTOP_DIR}/assets/icon.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/mobile-rclone.png"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
export APPDIR="${HERE}"
export LD_LIBRARY_PATH="${HERE}/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export MOBILE_RCLONE_BRIDGE_LIB="${HERE}/usr/lib/librclonebridge.so"
exec "${HERE}/usr/bin/mobile-rclone-desktop" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

echo "==> [4/4] Packaging AppImage -> ${OUT_APPIMAGE}..."
mkdir -p "${DIST_DIR}"
APPIMAGETOOL_BIN="${APPIMAGETOOL:-}"
if [[ -z "${APPIMAGETOOL_BIN}" ]]; then
  if command -v appimagetool >/dev/null 2>&1; then
    APPIMAGETOOL_BIN="$(command -v appimagetool)"
  else
    TOOL_CACHE="${DIST_DIR}/tools/appimagetool-x86_64.AppImage"
    mkdir -p "$(dirname "${TOOL_CACHE}")"
    if [[ ! -x "${TOOL_CACHE}" ]]; then
      echo "Downloading appimagetool-x86_64.AppImage..."
      curl -fsSL -o "${TOOL_CACHE}" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
      chmod +x "${TOOL_CACHE}"
    fi
    APPIMAGETOOL_BIN="${TOOL_CACHE}"
  fi
fi

ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL_BIN}" "${APPDIR}" "${OUT_APPIMAGE}"
chmod +x "${OUT_APPIMAGE}"
ls -lh "${OUT_APPIMAGE}"
echo "==> Done! Launch with: ${OUT_APPIMAGE}"
