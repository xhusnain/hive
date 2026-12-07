#!/bin/bash
# Hive installer for macOS.
#   curl -fsSL https://raw.githubusercontent.com/xhusnain/hive/main/install.sh | bash
# Downloads the latest Hive .dmg for this Mac's chip, copies Hive.app into
# /Applications and clears the download quarantine so macOS opens it.
set -euo pipefail

REPO="xhusnain/hive"
INSTALL_DIR="${HIVE_INSTALL_DIR:-/Applications}"

if [ "$(uname -s)" != "Darwin" ]; then
  echo "This installer is for macOS. For Linux and Windows, see https://github.com/$REPO#download" >&2
  exit 1
fi

case "$(uname -m)" in
  arm64) ASSET="Hive-macOS-apple-silicon.dmg" ;;
  x86_64) ASSET="Hive-macOS-intel.dmg" ;;
  *) echo "Unsupported Mac architecture: $(uname -m)" >&2; exit 1 ;;
esac

TMP="$(mktemp -d)"
MOUNT="$TMP/mnt"
cleanup() {
  hdiutil detach "$MOUNT" -quiet >/dev/null 2>&1 || true
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "Downloading $ASSET..."
curl -fL --progress-bar -o "$TMP/$ASSET" "https://github.com/$REPO/releases/latest/download/$ASSET"

mkdir -p "$MOUNT"
hdiutil attach "$TMP/$ASSET" -nobrowse -readonly -quiet -mountpoint "$MOUNT"

APP="$(find "$MOUNT" -maxdepth 1 -name '*.app' | head -n 1)"
if [ -z "$APP" ]; then
  echo "No app found in $ASSET" >&2
  exit 1
fi

if pgrep -xq hive; then
  echo "Hive is running. Quit it, then run this installer again." >&2
  exit 1
fi

DEST="$INSTALL_DIR/Hive.app"
SUDO=""
[ -w "$INSTALL_DIR" ] || SUDO="sudo"

echo "Installing to $DEST..."
$SUDO rm -rf "$DEST"
$SUDO ditto "$APP" "$DEST"
$SUDO xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

echo "Hive is installed. Opening it..."
open "$DEST"
