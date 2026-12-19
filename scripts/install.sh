#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# Imposter Automated Installer for macOS (Apple Silicon)
# Repository: https://github.com/sibansal/imposter
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/sibansal/imposter/main/scripts/install.sh | bash
# ==============================================================================

BOLD="\033[1m"
GREEN="\033[32m"
BLUE="\033[34m"
YELLOW="\033[33m"
RED="\033[31m"
RESET="\033[0m"

echo -e "${BOLD}${BLUE}"
cat << 'EOF'
    ____                           __           
   /  _/___ ___  ____  ____  _____/ /____  _____
   / // __ `__ \/ __ \/ __ \/ ___/ __/ _ \/ ___/
 _/ // / / / / / /_/ / /_/ (__  ) /_/  __/ /    
/___/_/ /_/ /_/ .___/\____/____/\__/\___/_/     
             /_/                                
EOF
echo -e "${RESET}"
echo -e "${BOLD}Imposter — macOS Storage & Memory Analyzer Installer${RESET}"
echo "-----------------------------------------------------"

# 1. Verify operating system and architecture
OS="$(uname -s)"
ARCH="$(uname -m)"

if [ "$OS" != "Darwin" ]; then
  echo -e "${RED}Error: Imposter is only supported on macOS (Darwin). Detected: ${OS}${RESET}" >&2
  exit 1
fi

if [ "$ARCH" != "arm64" ]; then
  echo -e "${YELLOW}Warning: Imposter is natively compiled for Apple Silicon (arm64).${RESET}"
  echo -e "${YELLOW}Detected architecture: ${ARCH}. The application may require Rosetta 2.${RESET}"
fi

# 2. Determine target version and download URL
REPO="sibansal/imposter"
TEMP_DIR="$(mktemp -d /tmp/imposter-install.XXXXXX)"
MOUNT_DIR=""

cleanup() {
  if [ -n "$MOUNT_DIR" ] && [ -d "$MOUNT_DIR" ]; then
    diskutil eject "$MOUNT_DIR" >/dev/null 2>&1 || hdiutil detach "$MOUNT_DIR" -force >/dev/null 2>&1 || true
  fi
  rm -rf "$TEMP_DIR"
}
trap cleanup EXIT INT TERM

RELEASE_JSON=""
DMG_URL=""
ZIP_URL=""
VERSION=""

if [ -n "${IMPOSTER_LOCAL_DMG:-}" ] && [ -f "${IMPOSTER_LOCAL_DMG}" ]; then
  DMG_PATH="${TEMP_DIR}/Imposter.dmg"
  echo -e "==> ${GREEN}Using local DMG: ${IMPOSTER_LOCAL_DMG}${RESET}"
  cp "${IMPOSTER_LOCAL_DMG}" "$DMG_PATH"
else
  echo -e "==> ${BLUE}Locating latest release from GitHub (${REPO})...${RESET}"

  if command -v curl >/dev/null 2>&1; then
    if [ -n "${IMPOSTER_VERSION:-}" ]; then
      TAG="${IMPOSTER_VERSION#v}"
      TAG="v${TAG}"
      RELEASE_JSON="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/tags/${TAG}" 2>/dev/null || true)"
    else
      RELEASE_JSON="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null || true)"
    fi
  fi

  if [ -n "$RELEASE_JSON" ]; then
    VERSION="$(echo "$RELEASE_JSON" | grep -m1 '"tag_name":' | sed -E 's/.*"tag_name": *"([^"]+)".*/\1/' || true)"
    DMG_URL="$(echo "$RELEASE_JSON" | grep -m1 '"browser_download_url":.*\.dmg"' | sed -E 's/.*"browser_download_url": *"([^"]+)".*/\1/' || true)"
    ZIP_URL="$(echo "$RELEASE_JSON" | grep -m1 '"browser_download_url":.*\.zip"' | sed -E 's/.*"browser_download_url": *"([^"]+)".*/\1/' || true)"
  fi

  # Fallback if API rate-limited or no release marked latest
  if [ -z "$DMG_URL" ] && [ -z "$ZIP_URL" ]; then
    RAW_VER="${IMPOSTER_VERSION:-v0.1.0}"
    TAG="v${RAW_VER#v}"
    VERSION="$TAG"
    DMG_URL="https://github.com/${REPO}/releases/download/${TAG}/Imposter-${TAG}-arm64.dmg"
  fi

  echo -e "==> Target Version: ${GREEN}${VERSION:-latest}${RESET}"

  if [ -n "$DMG_URL" ]; then
    echo -e "==> Download URL:   ${BLUE}${DMG_URL}${RESET}"
    DMG_PATH="${TEMP_DIR}/Imposter.dmg"
    echo -e "==> Downloading Imposter disk image..."
    if ! curl -fL --progress-bar "$DMG_URL" -o "$DMG_PATH"; then
      ALT_DMG_URL="https://github.com/${REPO}/releases/download/${VERSION}/Imposter-${VERSION#v}-arm64.dmg"
      echo -e "==> Retrying with alternate artifact path: ${ALT_DMG_URL}..."
      curl -fL --progress-bar "$ALT_DMG_URL" -o "$DMG_PATH"
    fi
  elif [ -n "$ZIP_URL" ]; then
    echo -e "==> Download URL:   ${BLUE}${ZIP_URL}${RESET}"
    ZIP_PATH="${TEMP_DIR}/Imposter.zip"
    echo -e "==> Downloading Imposter archive..."
    curl -fL --progress-bar "$ZIP_URL" -o "$ZIP_PATH"
  fi
fi

# 3. Extract or mount Imposter.app
APP_SOURCE=""
if [ -n "${DMG_PATH:-}" ] && [ -s "${DMG_PATH:-}" ]; then
  MOUNT_DIR="${TEMP_DIR}/mount"
  mkdir -p "$MOUNT_DIR"
  echo -e "==> Mounting DMG image..."
  hdiutil attach "$DMG_PATH" -nobrowse -readonly -mountpoint "$MOUNT_DIR" -quiet
  APP_SOURCE="${MOUNT_DIR}/Imposter.app"
elif [ -n "${ZIP_PATH:-}" ] && [ -s "${ZIP_PATH:-}" ]; then
  EXTRACT_DIR="${TEMP_DIR}/extract"
  mkdir -p "$EXTRACT_DIR"
  echo -e "==> Extracting zip archive..."
  ditto -x -k "$ZIP_PATH" "$EXTRACT_DIR"
  APP_SOURCE="${EXTRACT_DIR}/Imposter.app"
else
  echo -e "${RED}Error: Failed to download Imposter release artifact.${RESET}" >&2
  exit 1
fi

if [ ! -d "$APP_SOURCE" ]; then
  echo -e "${RED}Error: Imposter.app not found inside release artifact.${RESET}" >&2
  exit 1
fi

# 4. Stop existing instance if running
if pgrep -x "Imposter" >/dev/null 2>&1; then
  echo -e "==> ${YELLOW}Stopping currently running Imposter instance...${RESET}"
  killall "Imposter" >/dev/null 2>&1 || true
  sleep 1
fi

# 5. Install to /Applications
TARGET_APP="/Applications/Imposter.app"
echo -e "==> Installing Imposter to ${GREEN}${TARGET_APP}${RESET}..."
if [ -d "$TARGET_APP" ]; then
  rm -rf "$TARGET_APP"
fi

ditto "$APP_SOURCE" "$TARGET_APP"

# 6. Unmount DMG if mounted
if [ -n "$MOUNT_DIR" ] && [ -d "$MOUNT_DIR" ]; then
  echo -e "==> Unmounting DMG..."
  diskutil eject "$MOUNT_DIR" >/dev/null 2>&1 || hdiutil detach "$MOUNT_DIR" -force >/dev/null 2>&1 || true
  MOUNT_DIR=""
fi

# 7. Clear Gatekeeper quarantine attributes
echo -e "==> ${GREEN}Clearing Gatekeeper quarantine attribute...${RESET}"
xattr -cr "$TARGET_APP" 2>/dev/null || true

# 8. Verify code signature
if command -v codesign >/dev/null 2>&1; then
  if codesign --verify --deep --strict "$TARGET_APP" >/dev/null 2>&1; then
    echo -e "==> ${GREEN}Code signature verified successfully.${RESET}"
  fi
fi

echo ""
echo -e "${BOLD}${GREEN}✔ Imposter has been successfully installed to /Applications!${RESET}"
echo ""
echo "You can launch Imposter from Spotlight (Cmd+Space -> Imposter),"
echo "Launchpad, or by running:"
echo "    open /Applications/Imposter.app"
echo ""

# Launch if in interactive terminal
if [ -t 0 ] && [ "${CI:-}" != "true" ]; then
  read -r -p "Would you like to open Imposter now? [Y/n] " RESP
  case "$RESP" in
    [nN][oO]|[nN])
      echo "Enjoy using Imposter!"
      ;;
    *)
      open "$TARGET_APP"
      ;;
  esac
else
  open "$TARGET_APP" || true
fi
