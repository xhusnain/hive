#!/usr/bin/env bash
# Hive installer for macOS and Linux: builds Hive from source and installs it.
#
#   curl -fsSL https://raw.githubusercontent.com/xhusnain/hive/main/install.sh | bash
#
# Run the same command again to update to the latest code on main.
#
# What it does:
#   1. Installs the build tools if they're missing (Rust; on macOS protobuf and
#      pkgconf through Homebrew; on Debian/Ubuntu the -dev packages, with sudo).
#   2. Downloads Hive's source to ~/.local/share/hive/src (or updates it).
#   3. Builds an optimized Hive. The first build takes a while (often 20-60
#      minutes); later updates reuse the build cache and are much faster.
#   4. macOS: puts Hive.app in /Applications.
#      Linux: puts Hive in ~/.local/share/hive, the `hive` command in
#      ~/.local/bin and Hive in your applications menu.
#
# Options (environment variables):
#   HIVE_SRC_DIR      where the source is kept (default ~/.local/share/hive/src)
#   HIVE_INSTALL_DIR  macOS: folder for Hive.app (default /Applications)
#                     Linux: folder for Hive (default ~/.local/share/hive)
#   HIVE_BRANCH       branch to build (default main)
set -euo pipefail

REPO_URL="${HIVE_REPO_URL:-https://github.com/xhusnain/hive.git}"
BRANCH="${HIVE_BRANCH:-main}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
SRC="${HIVE_SRC_DIR:-$DATA_HOME/hive/src}"
OS="$(uname -s)"

LOG="$DATA_HOME/hive/install.log"

say() { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
die() { printf '\033[0;31mError:\033[0m %s\n' "$*" >&2; exit 1; }

# Runs a long step with its output in $LOG and one line of progress on screen.
quietly() {
  local label="$1" start=$SECONDS pid status
  shift
  printf '\n==> %s\n' "$label" >>"$LOG"
  "$@" >>"$LOG" 2>&1 &
  pid=$!
  while kill -0 "$pid" 2>/dev/null; do
    printf '\r\033[1;33m==>\033[0m %s (%dm %02ds)' "$label" $(((SECONDS - start) / 60)) $(((SECONDS - start) % 60))
    sleep 1
  done
  status=0
  wait "$pid" || status=$?
  printf '\r\033[K'
  if [ "$status" -ne 0 ]; then
    tail -n 30 "$LOG" >&2
    die "$label failed. The full log is in $LOG"
  fi
  say "$label: done in $(((SECONDS - start) / 60))m $(((SECONDS - start) % 60))s"
}

# True if a Hive window is open (Hive.app on macOS, the hive command on Linux).
hive_is_running() {
  pgrep -x hive >/dev/null 2>&1 ||
    ps -axo comm= 2>/dev/null | grep -qE '(^|/)hive$'
}

case "$OS" in
  Darwin | Linux) ;;
  *) die "this installer supports macOS and Linux." ;;
esac
command -v git >/dev/null || die "git is needed. Install it, then run this again."
command -v curl >/dev/null || die "curl is needed. Install it, then run this again."

# ---- 1. Build tools ---------------------------------------------------------

if [ "$OS" = Darwin ]; then
  xcode-select -p >/dev/null 2>&1 || die "Xcode is needed (Hive's shaders are built with Apple's Metal tools). Install Xcode from the App Store, open it once, then run this again."
  command -v brew >/dev/null || die "Homebrew is needed for two build tools. Install it from https://brew.sh, then run this again."
  for tool in protobuf pkgconf; do
    brew list --formula "$tool" >/dev/null 2>&1 || { say "Installing $tool..."; brew install "$tool"; }
  done
  xcrun -f metal >/dev/null 2>&1 || {
    say "Installing Apple's Metal toolchain..."
    xcodebuild -downloadComponent MetalToolchain
  }
fi

if ! command -v cargo >/dev/null; then
  say "Installing Rust..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
# shellcheck disable=SC1091
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
command -v cargo >/dev/null || die "Rust didn't install; see https://rustup.rs"

# ---- 2. Source --------------------------------------------------------------

if [ -d "$SRC/.git" ]; then
  say "Updating the Hive source in $SRC..."
  git -C "$SRC" fetch --depth 1 origin "$BRANCH"
  git -C "$SRC" checkout -q -B "$BRANCH" FETCH_HEAD
else
  say "Downloading the Hive source to $SRC..."
  mkdir -p "$(dirname "$SRC")"
  git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$SRC"
fi
cd "$SRC"
# The Updates page in Settings compares this commit with GitHub.
HIVE_COMMIT="$(git rev-parse HEAD)"
export HIVE_COMMIT
mkdir -p "$(dirname "$LOG")"
: >"$LOG"
say "Building Hive from commit ${HIVE_COMMIT:0:7}. The first build often takes 20-60 minutes."
say "Build output goes to $LOG"

if [ "$OS" = Linux ]; then
  if grep -qiE '^(ID|ID_LIKE)=.*(debian|ubuntu)' /etc/os-release 2>/dev/null; then
    say "Installing build packages (needs sudo)..."
    ./script/linux/install_build_deps
    sudo apt-get install -y libwayland-dev libxkbcommon-dev libx11-xcb-dev libxcursor-dev libxi-dev
  else
    say "Not Debian/Ubuntu: install a C toolchain, cmake, clang, protobuf (protoc 3.15+), and the"
    say "development packages for OpenSSL, fontconfig, freetype, expat, ALSA, Wayland, xkbcommon,"
    say "X11-xcb, Xcursor and Xi, if you haven't. Continuing..."
  fi
fi

# cargo-about writes the third-party license file bundled with Hive.
quietly "Preparing build tools" ./script/install_cargo_release_deps --no-build-deps

# ---- 3 and 4. Build and install ---------------------------------------------

if [ "$OS" = Darwin ]; then
  quietly "Preparing the app bundler" ./script/install_cargo_bundle
  quietly "Building Hive" ./script/macos/bundle --channel oss --selfsign --skip-dmg
  APP="target/release-lto/bundle/osx/Hive.app"
  [ -d "$APP" ] || APP="$(find target -maxdepth 6 -type d -path '*bundle/osx/Hive.app' | head -n 1)"
  [ -d "$APP" ] || die "the build finished but Hive.app wasn't found."

  INSTALL_DIR="${HIVE_INSTALL_DIR:-/Applications}"
  DEST="$INSTALL_DIR/Hive.app"
  SUDO=""
  [ -w "$INSTALL_DIR" ] || SUDO="sudo"
  say "Installing to $DEST..."
  # Copy next to the old app, then swap, so a failed copy leaves the old one.
  $SUDO rm -rf "$DEST.new"
  $SUDO ditto "$APP" "$DEST.new"
  $SUDO rm -rf "$DEST"
  $SUDO mv "$DEST.new" "$DEST"
  if hive_is_running; then
    say "Hive is installed. Quit and reopen Hive to use the new version."
  else
    say "Hive is installed. Opening it..."
    open "$DEST"
  fi
else
  PROFILE=release-lto
  quietly "Building Hive" cargo build --profile "$PROFILE" -p warp --bin hive --features release_bundle,gui
  BIN="target/$PROFILE/hive"

  INSTALL_DIR="${HIVE_INSTALL_DIR:-$DATA_HOME/hive/app}"
  say "Installing to $INSTALL_DIR..."
  rm -rf "$INSTALL_DIR.new"
  mkdir -p "$INSTALL_DIR.new"
  install -m755 "$BIN" "$INSTALL_DIR.new/hive"
  SETTINGS_SCHEMA_EXECUTABLE="$PWD/$BIN" \
    quietly "Copying resources" ./script/prepare_bundled_resources "$INSTALL_DIR.new/resources" oss
  rm -rf "$INSTALL_DIR"
  mv "$INSTALL_DIR.new" "$INSTALL_DIR"

  mkdir -p "$HOME/.local/bin"
  ln -sf "$INSTALL_DIR/hive" "$HOME/.local/bin/hive"

  APP_ID=dev.hive.Hive
  for size in 16x16 32x32 64x64 128x128 256x256 512x512; do
    icon="app/channels/oss/icon/no-padding/$size.png"
    [ -f "$icon" ] && install -Dm644 "$icon" "$DATA_HOME/icons/hicolor/$size/apps/$APP_ID.png"
  done
  mkdir -p "$DATA_HOME/applications"
  sed "s|^Exec=hive|Exec=$INSTALL_DIR/hive|" "app/channels/oss/$APP_ID.desktop" \
    > "$DATA_HOME/applications/$APP_ID.desktop"
  command -v update-desktop-database >/dev/null && update-desktop-database "$DATA_HOME/applications" || true

  if hive_is_running; then
    say "Hive is installed. Quit and reopen Hive to use the new version."
  else
    say "Hive is installed. Open it from your applications menu, or run: hive"
  fi
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) say "Add ~/.local/bin to your PATH to run \`hive\` from a terminal." ;;
  esac
fi
