#!/usr/bin/env bash
set -euo pipefail

# Imposter macOS Apple Silicon Release Packaging Script
# Produces dist/Imposter.app, a compressed .dmg, a .zip archive, and SHA256SUMS.txt.

cd "$(dirname "$0")/.."

VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
TAG="${RELEASE_TAG:-v${VERSION}}"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
DMG_NAME="Imposter-${TAG}-arm64.dmg"
ZIP_NAME="Imposter-${TAG}-arm64.zip"

echo "==> Running tests (cargo test)..."
cargo test

echo "==> Building and bundling Imposter.app..."
./scripts/bundle.sh

if [ "${SIGN_IDENTITY}" != "-" ]; then
  echo "==> Re-signing Imposter.app with identity '${SIGN_IDENTITY}'..."
  codesign --force --deep --options runtime --sign "${SIGN_IDENTITY}" "dist/Imposter.app"
fi

echo "==> Verifying code signature on dist/Imposter.app..."
codesign --verify --deep --strict --verbose=2 "dist/Imposter.app"

echo "==> Cleaning previous release archives in dist/..."
rm -f dist/*.dmg dist/*.zip dist/checksums.txt dist/SHA256SUMS.txt

# Build a clean DMG staging directory with Imposter.app and an /Applications symlink
STAGING_DIR="$(mktemp -d /tmp/imposter-dmg.XXXXXX)"
trap 'rm -rf "$STAGING_DIR"' EXIT

ditto "dist/Imposter.app" "${STAGING_DIR}/Imposter.app"
ln -s /Applications "${STAGING_DIR}/Applications"

echo "==> Creating disk image dist/${DMG_NAME}..."
hdiutil create \
  -volname "Imposter" \
  -srcfolder "$STAGING_DIR" \
  -ov \
  -format UDZO \
  "dist/${DMG_NAME}" >/dev/null

codesign --force --sign "${SIGN_IDENTITY}" "dist/${DMG_NAME}" 2>/dev/null || true

echo "==> Creating zip archive dist/${ZIP_NAME}..."
ditto -c -k --sequesterRsrc --keepParent "dist/Imposter.app" "dist/${ZIP_NAME}"

echo "==> Generating SHA-256 checksums..."
(
  cd dist
  {
    shasum -a 256 "${DMG_NAME}"
    shasum -a 256 "${ZIP_NAME}"
  } > SHA256SUMS.txt
  cp SHA256SUMS.txt checksums.txt
  cat SHA256SUMS.txt
)

echo ""
echo "==> Release artifacts ready in dist/:"
ls -lh "dist/${DMG_NAME}" "dist/${ZIP_NAME}" dist/SHA256SUMS.txt
