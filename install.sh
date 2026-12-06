#!/usr/bin/env sh
# Dalang Harness Unix Installer (Linux & macOS, verifies SHA-256)
set -eu

REPO="nuellpr/Dalang-Harness"
BASE_URL="https://github.com/${REPO}/releases/latest/download"
INSTALL_DIR="${DALANG_INSTALL_DIR:-$HOME/.local/bin}"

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

ARCHIVE="dalang-${TARGET}.tar.gz"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Mengunduh ${ARCHIVE} dari GitHub Releases..."
curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}"
curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt"

EXPECTED="$(grep " ${ARCHIVE}\$" "${TMP_DIR}/SHA256SUMS.txt" | awk '{print $1}' | head -n 1)"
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

mkdir -p "$INSTALL_DIR"
tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$INSTALL_DIR"
chmod +x "${INSTALL_DIR}/dalang"

echo "Dalang Harness terpasang di: ${INSTALL_DIR}/dalang"
case ":$PATH:" in
  *":${INSTALL_DIR}:"*) ;;
  *) echo "Tambahkan ke PATH Anda: export PATH=\"${INSTALL_DIR}:\$PATH\"" ;;
esac
