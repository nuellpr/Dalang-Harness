#!/usr/bin/env sh
# Harness Unix Installer (Linux & macOS, verifies SHA-256)
set -eu

REPO="nuellpr/Dalang-Harness"
VERSION="${HARNESS_VERSION:-${DALANG_VERSION:-latest}}"
if ! printf '%s\n' "$VERSION" | grep -Eq '^(latest|v?[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z]+)*)$'; then
  echo "Format HARNESS_VERSION tidak valid: ${VERSION} (gunakan 'latest' atau semver seperti 'v0.1.0')." >&2
  exit 1
fi
if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
  case "$VERSION" in
    v*) ;;
    *) VERSION="v${VERSION}" ;;
  esac
  BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi
INSTALL_DIR="${HARNESS_INSTALL_DIR:-${DALANG_INSTALL_DIR:-$HOME/.local/bin}}"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "${OS}:${ARCH}" in
  Linux:x86_64)  TARGET="x86_64-unknown-linux-gnu" ;;
  Darwin:x86_64) TARGET="x86_64-apple-darwin" ;;
  Darwin:arm64)  TARGET="aarch64-apple-darwin" ;;
  *)
    echo "Platform tidak didukung oleh prebuilt binary (${OS}/${ARCH}). Gunakan: cargo install --path ." >&2
    exit 1
    ;;
esac

ARCHIVE="harness-${TARGET}.tar.gz"
TMP_DIR="$(mktemp -d)"
STAGE_BIN=""
trap 'rm -rf "$TMP_DIR"; [ -n "${STAGE_BIN:-}" ] && rm -f "$STAGE_BIN"' EXIT

echo "Mengunduh ${ARCHIVE} dari GitHub Releases..."
curl --proto '=https' --tlsv1.2 -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}"
curl --proto '=https' --tlsv1.2 -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt"

EXPECTED="$(tr -d '\r' < "${TMP_DIR}/SHA256SUMS.txt" | awk -v f="$ARCHIVE" '$2 == f || $2 == "*"f {print $1; exit}')"
if [ -z "$EXPECTED" ]; then
  echo "Checksum untuk ${ARCHIVE} tidak ditemukan di SHA256SUMS.txt." >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL="$(shasum -a 256 "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
else
  echo "sha256sum/shasum tidak ditemukan; gagal memverifikasi integritas file." >&2
  exit 1
fi

if [ "$ACTUAL" != "$EXPECTED" ]; then
  echo "Verifikasi SHA-256 gagal! expected=${EXPECTED} actual=${ACTUAL}" >&2
  exit 1
fi
echo "Checksum SHA-256 terverifikasi."

mkdir -p "${TMP_DIR}/extract" "$INSTALL_DIR"
tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "${TMP_DIR}/extract"
if [ ! -f "${TMP_DIR}/extract/harness" ]; then
  echo "Binary harness tidak ditemukan di dalam arsip." >&2
  exit 1
fi
STAGE_BIN="${INSTALL_DIR}/.harness.tmp.$$"
cp -f "${TMP_DIR}/extract/harness" "${STAGE_BIN}"
chmod +x "${STAGE_BIN}"
mv -f "${STAGE_BIN}" "${INSTALL_DIR}/harness"

echo "Harness terpasang di: ${INSTALL_DIR}/harness"
case ":$PATH:" in
  *":${INSTALL_DIR}:"*) ;;
  *) echo "Tambahkan ke PATH Anda: export PATH=\"${INSTALL_DIR}:\$PATH\"" ;;
esac
