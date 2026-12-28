#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
GO_DIR="${ROOT_DIR}/go-core"
OUT_DIR="${OUT_DIR:-${ROOT_DIR}/desktop-rs/native}"
TARGET_OS="${TARGET_OS:-$(uname -s | tr '[:upper:]' '[:lower:]')}"
TARGET_ARCH="${TARGET_ARCH:-amd64}"

mkdir -p "${OUT_DIR}"

case "${TARGET_OS}" in
  linux)
    LIB_NAME="librclonebridge.so"
    GOOS_VAL="linux"
    ;;
  windows|mingw*|msys*|cygwin*)
    LIB_NAME="rclonebridge.dll"
    GOOS_VAL="windows"
    ;;
  darwin)
    LIB_NAME="librclonebridge.dylib"
    GOOS_VAL="darwin"
    ;;
  *)
    echo "Unsupported TARGET_OS: ${TARGET_OS}" >&2
    exit 1
    ;;
esac

echo "==> Building embedded Go rclone desktop bridge (${GOOS_VAL}/${TARGET_ARCH}) -> ${OUT_DIR}/${LIB_NAME}"
(
  cd "${GO_DIR}"
  CGO_ENABLED=1 \
  GOOS="${GOOS_VAL}" \
  GOARCH="${TARGET_ARCH}" \
  go build -buildmode=c-shared -trimpath -ldflags="-s -w" \
    -o "${OUT_DIR}/${LIB_NAME}" \
    ./desktop
)

rm -f "${OUT_DIR}/${LIB_NAME%.so}.h" "${OUT_DIR}/${LIB_NAME%.dll}.h" "${OUT_DIR}/${LIB_NAME%.dylib}.h"
ls -lh "${OUT_DIR}/${LIB_NAME}"
