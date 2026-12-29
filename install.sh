#!/usr/bin/env bash
set -euo pipefail

REPO="rufatazizzade/vector"
OS="$(uname -s)"
ARCH="$(uname -m)"

case "${OS}-${ARCH}" in
  Darwin-arm64) ARTIFACT="vector-macos-arm64" ;;
  Linux-x86_64) ARTIFACT="vector-linux-x64" ;;
  *)
    echo "Unsupported platform: ${OS}-${ARCH}. Build from source with: cargo install --git https://github.com/${REPO}" >&2
    exit 1
    ;;
esac

VERSION="${VECTOR_VERSION:-latest}"
if [ "${VERSION}" = "latest" ]; then
  URL="https://github.com/${REPO}/releases/latest/download/${ARTIFACT}.tar.gz"
else
  URL="https://github.com/${REPO}/releases/download/${VERSION}/${ARTIFACT}.tar.gz"
fi

INSTALL_DIR="${VECTOR_INSTALL_DIR:-/usr/local/bin}"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "Downloading ${URL}..."
curl -fsSL "${URL}" -o "${TMP_DIR}/${ARTIFACT}.tar.gz"
tar -xzf "${TMP_DIR}/${ARTIFACT}.tar.gz" -C "${TMP_DIR}"
chmod +x "${TMP_DIR}/${ARTIFACT}"
mv "${TMP_DIR}/${ARTIFACT}" "${INSTALL_DIR}/vector"

echo "Installed vector to ${INSTALL_DIR}/vector"
"${INSTALL_DIR}/vector" --version || true
