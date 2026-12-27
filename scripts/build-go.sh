#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
GO_CORE_DIR="${ROOT_DIR}/go-core"
JNILIBS_DIR="${ROOT_DIR}/app/src/main/jniLibs"

ANDROID_HOME="${ANDROID_HOME:-/opt/android-sdk}"
NDK_DIR="${ANDROID_NDK_HOME:-$(ls -d "${ANDROID_HOME}"/ndk/* 2>/dev/null | sort -V | tail -n 1)}"
if [[ -z "${NDK_DIR}" || ! -d "${NDK_DIR}" ]]; then
  echo "ERROR: Android NDK not found under ${ANDROID_HOME}/ndk" >&2
  exit 1
fi

HOST_TAG="linux-x86_64"
TOOLCHAIN="${NDK_DIR}/toolchains/llvm/prebuilt/${HOST_TAG}/bin"
API_LEVEL="${ANDROID_API_LEVEL:-26}"
ABIS="${ABIS:-arm64-v8a}"

echo "Using NDK: ${NDK_DIR}"
echo "Building ABIs: ${ABIS} (API ${API_LEVEL})"

build_abi() {
  local abi="$1"
  local goarch=""
  local goarm=""
  local cc=""

  case "${abi}" in
    arm64-v8a)
      goarch="arm64"
      cc="${TOOLCHAIN}/aarch64-linux-android${API_LEVEL}-clang"
      ;;
    armeabi-v7a)
      goarch="arm"
      goarm="7"
      cc="${TOOLCHAIN}/armv7a-linux-androideabi${API_LEVEL}-clang"
      ;;
    x86_64)
      goarch="amd64"
      cc="${TOOLCHAIN}/x86_64-linux-android${API_LEVEL}-clang"
      ;;
    *)
      echo "Unsupported ABI: ${abi}" >&2
      exit 1
      ;;
  esac

  local out_dir="${JNILIBS_DIR}/${abi}"
  mkdir -p "${out_dir}"
  echo "--> Compiling librclonebridge.so for ${abi} (GOARCH=${goarch})..."

  (
    cd "${GO_CORE_DIR}"
    CGO_ENABLED=1 \
    GOOS=android \
    GOARCH="${goarch}" \
    GOARM="${goarm}" \
    CC="${cc}" \
    CGO_LDFLAGS="-Wl,-z,max-page-size=16384" \
    go build \
      -trimpath \
      -buildmode=c-shared \
      -ldflags="-s -w" \
      -o "${out_dir}/librclonebridge.so" \
      ./android
  )
  # Remove generated C header from jniLibs so Gradle only packages .so files.
  rm -f "${out_dir}/librclonebridge.h"
  ls -lh "${out_dir}/librclonebridge.so"
}

for abi in ${ABIS}; do
  build_abi "${abi}"
done

echo "Done building native rclone libraries."
