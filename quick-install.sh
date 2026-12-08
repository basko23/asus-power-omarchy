#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# One-command installer & updater for ASUS Power (Omarchy Shell Plugin)
set -euo pipefail

REPO_SLUG="${ASUS_POWER_REPO_SLUG:-basko23/asus-power-omarchy}"
REPO_URL="${ASUS_POWER_REPO:-https://github.com/${REPO_SLUG}.git}"
INSTALL_DIR="${ASUS_POWER_DIR:-$HOME/.local/share/asus-power-omarchy}"

export PATH="$HOME/.local/share/mise/shims:$HOME/.cargo/bin:$PATH"

log() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
err() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

command -v git >/dev/null 2>&1 || err "git is required. Install it with: sudo pacman -S git"

TARGET_REF="${ASUS_POWER_REF:-}"
if [[ -z "$TARGET_REF" ]] && command -v curl >/dev/null 2>&1; then
  resolved="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO_SLUG}/releases/latest" 2>/dev/null || true)"
  if [[ "$resolved" == */releases/tag/* ]]; then
    TARGET_REF="${resolved##*/releases/tag/}"
  fi
fi
TARGET_REF="${TARGET_REF:-main}"

if [[ -d "$INSTALL_DIR/.git" ]]; then
  log "Updating checkout in $INSTALL_DIR to ${TARGET_REF}..."
  if [[ "$TARGET_REF" == v* ]]; then
    git -C "$INSTALL_DIR" fetch --depth 1 origin "refs/tags/${TARGET_REF}:refs/tags/${TARGET_REF}"
    git -C "$INSTALL_DIR" checkout -q --force "$TARGET_REF"
  else
    git -C "$INSTALL_DIR" fetch --depth 1 origin "$TARGET_REF"
    git -C "$INSTALL_DIR" checkout -q --force FETCH_HEAD
  fi
else
  log "Cloning ASUS Power (${TARGET_REF}) into $INSTALL_DIR..."
  mkdir -p "$(dirname "$INSTALL_DIR")"
  git clone --depth 1 --branch "$TARGET_REF" "$REPO_URL" "$INSTALL_DIR"
fi

cd "$INSTALL_DIR"

use_prebuilt=0
if [[ "${ASUS_POWER_BUILD_FROM_SOURCE:-0}" != "1" && "$TARGET_REF" == v* && "$(uname -m)" == "x86_64" ]] && command -v curl >/dev/null 2>&1; then
  log "Downloading prebuilt release binary (${TARGET_REF}, linux-x86_64)..."
  tmp_dir="$(mktemp -d)"
  release_base="https://github.com/${REPO_SLUG}/releases/download/${TARGET_REF}"
  if curl -fsSL "${release_base}/asus-power-omarchy-linux-x86_64" -o "$tmp_dir/asus-power-omarchy-linux-x86_64" \
    && curl -fsSL "${release_base}/SHA256SUMS" -o "$tmp_dir/SHA256SUMS" \
    && (cd "$tmp_dir" && sha256sum -c SHA256SUMS >/dev/null 2>&1); then
    mkdir -p target/release
    install -Dm755 "$tmp_dir/asus-power-omarchy-linux-x86_64" target/release/asus-power-omarchy
    use_prebuilt=1
    log "Verified prebuilt binary (SHA-256 OK)."
  else
    log "Prebuilt binary unavailable for ${TARGET_REF}; falling back to building from source..."
  fi
  rm -rf "$tmp_dir"
fi

if [[ "$use_prebuilt" == "0" ]]; then
  if ! command -v cargo >/dev/null 2>&1; then
    log "Rust toolchain (cargo) not found; installing..."
    if command -v mise >/dev/null 2>&1; then
      mise use -g rust@latest
      export PATH="$HOME/.local/share/mise/shims:$HOME/.cargo/bin:$PATH"
    elif command -v pacman >/dev/null 2>&1; then
      sudo pacman -S --needed --noconfirm rust
    else
      err "Install Rust (cargo) first: https://rustup.rs"
    fi
  fi
  log "Building release binary and installing Omarchy plugin..."
  ./install.sh user
else
  log "Installing Omarchy plugin..."
  ASUS_POWER_PREBUILT=1 ./install.sh user
fi

log "Installing system helper, systemd daemon, and Polkit rule..."
if [[ -t 0 ]] && command -v sudo >/dev/null 2>&1; then
  ./install.sh system
elif command -v pkexec >/dev/null 2>&1; then
  pkexec "$HOME/.local/bin/asus-power-omarchy" system-install
else
  log "Skipping system helper install (run '$INSTALL_DIR/install.sh system' or click Enable in the plugin)."
fi

if command -v omarchy-restart-shell >/dev/null 2>&1; then
  log "Restarting Omarchy shell..."
  omarchy-restart-shell >/dev/null 2>&1 || true
fi

log "ASUS Power (${TARGET_REF}) installed! Click the gauge icon in your Omarchy bar to open it."
