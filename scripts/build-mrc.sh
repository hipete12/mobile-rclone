#!/usr/bin/env bash
# Builds mrc, the version for the terminal, as one file with the Go core inside.
#
# It needs at least the glibc of the system it is built on, so releases are built on Ubuntu 22.04.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DESKTOP_DIR="${ROOT_DIR}/desktop-rs"
DIST_DIR="${ROOT_DIR}/dist-desktop"
TARGET_DIR="${CARGO_TARGET_DIR:-${DESKTOP_DIR}/target/mrc}"

echo "==> [1/3] Building the Go core (librclonebridge.a)..."
mkdir -p "${DESKTOP_DIR}/native" "${DIST_DIR}"
(
  cd "${ROOT_DIR}/go-core"
  CGO_ENABLED=1 go build -buildmode=c-archive -trimpath -ldflags="-s -w" \
    -o "${DESKTOP_DIR}/native/librclonebridge.a" ./desktop
)
rm -f "${DESKTOP_DIR}/native/librclonebridge.h"

echo "==> [2/3] Building mrc..."
(
  cd "${DESKTOP_DIR}"
  CARGO_TARGET_DIR="${TARGET_DIR}" CARGO_PROFILE_RELEASE_STRIP=true \
    cargo build --release --bin mrc --no-default-features --features static-bridge
)

echo "==> [3/3] Packing..."
tar -C "${TARGET_DIR}/release" --owner=0 --group=0 -czf "${DIST_DIR}/mrc-linux-x86_64.tar.gz" mrc
ls -lh "${TARGET_DIR}/release/mrc" "${DIST_DIR}/mrc-linux-x86_64.tar.gz"
