#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
binary="$PWD/target/release/asus-power-omarchy"
local_bin="$HOME/.local/bin/asus-power-omarchy"
plugin="$HOME/.config/omarchy/plugins/io.github.basko23.asus-power"

stop_and_verify_service() {
  local extra_arg="${1:-}"
  local load_state active_state sub_state main_pid
  if [[ ! -f /etc/systemd/system/asus-power-omarchy.service ]]; then
    load_state="$(systemctl show -p LoadState --value asus-power-omarchy.service 2>/dev/null || true)"
    if [[ "$load_state" != "loaded" ]]; then
      if [[ -n "$extra_arg" && -x /usr/local/bin/asus-power-omarchy ]]; then
        sudo /usr/local/bin/asus-power-omarchy restore-defaults "$extra_arg"
      fi
      return 0
    fi
  else
    load_state="$(systemctl show -p LoadState --value asus-power-omarchy.service)"
  fi
  sudo systemctl stop asus-power-omarchy.service
  active_state="$(systemctl show -p ActiveState --value asus-power-omarchy.service)"
  sub_state="$(systemctl show -p SubState --value asus-power-omarchy.service)"
  main_pid="$(systemctl show -p MainPID --value asus-power-omarchy.service)"
  if [[ "$active_state" != "inactive" && "$active_state" != "failed" ]] || [[ "$sub_state" != "dead" && "$sub_state" != "failed" ]] || [[ "$main_pid" != "0" ]]; then
    printf 'Refusing to continue: asus-power-omarchy.service did not stop cleanly (%s/%s, pid=%s).\n' "$active_state" "$sub_state" "$main_pid" >&2
    exit 1
  fi
  if [ -x /usr/local/bin/asus-power-omarchy ] && ! sudo /usr/local/bin/asus-power-omarchy restore-defaults ${extra_arg:+"$extra_arg"}; then
    sudo systemctl start asus-power-omarchy.service
    active_state="$(systemctl show -p ActiveState --value asus-power-omarchy.service)"
    if [[ "$active_state" != "active" ]]; then
      printf 'Failed to restart asus-power-omarchy.service after handoff failure (%s).\n' "$active_state" >&2
    fi
    exit 1
  fi
  sudo systemctl disable asus-power-omarchy.service || true
}

case "${1:-user}" in
  install)
    "$0" user
    "$0" system
    if command -v omarchy-restart-shell >/dev/null 2>&1; then
      omarchy-restart-shell >/dev/null 2>&1 || true
    fi
    ;;
  user)
    if [[ -d .git && -n "$(git status --porcelain --untracked-files=no)" && "${ASUS_POWER_ALLOW_DIRTY:-0}" != "1" ]]; then
      printf 'Refusing to build from a dirty working tree. Commit/stash changes or set ASUS_POWER_ALLOW_DIRTY=1.\n' >&2
      exit 1
    fi
    cargo build --release --locked
    install -Dm755 "$binary" "$local_bin"
    src_real="$(realpath "$PWD")"
    dst_real="$(realpath -m "$plugin")"
    if [[ "$src_real" != "$dst_real" ]]; then
      for file in manifest.json Panel.qml LimitRow.qml FanCurve.qml ModeEditor.qml ModeGrid.qml ModeUi.js BoundDropdown.qml InlineChoices.qml SectionCard.qml InfoHint.qml LaptopHero.qml i18n/en.json i18n/ru.json; do
        install -Dm644 "$file" "$plugin/$file"
      done
    fi
    printf '%s\n' "$PWD" > "$plugin/.source-dir"
    omarchy plugin validate "$plugin"
    "$local_bin" integrate enable
    ;;
  system)
    if [[ -d .git ]]; then
      if [[ -n "$(git status --porcelain --untracked-files=no)" && "${ASUS_POWER_ALLOW_DIRTY:-0}" != "1" ]]; then
        printf 'Refusing to install root helper from a dirty working tree. Set ASUS_POWER_ALLOW_DIRTY=1 to override.\n' >&2
        exit 1
      fi
      if [[ -n "$(git symbolic-ref --short -q HEAD || true)" && "${ASUS_POWER_ALLOW_BRANCH:-0}" != "1" ]]; then
        printf 'Checkout a pinned commit in detached HEAD (git checkout --detach <40-char-sha>) before installing as root, or set ASUS_POWER_ALLOW_BRANCH=1.\n' >&2
        exit 1
      fi
      expected_sha="$(git rev-parse HEAD)"
      printf 'Building root helper from exact commit %s...\n' "$expected_sha"
      cargo build --release --locked
      built_sha="$("$binary" version | awk '{print $2}')"
      if [[ "$built_sha" != "$expected_sha" ]]; then
        printf 'Built binary commit (%s) does not match checkout (%s).\n' "$built_sha" "$expected_sha" >&2
        exit 1
      fi
    else
      cargo build --release --locked
    fi
    test -x "$binary"
    sudo install -Dm755 "$binary" /usr/local/bin/asus-power-omarchy
    sudo install -Dm644 asus-power-omarchy.service /etc/systemd/system/asus-power-omarchy.service
    sudo install -Dm644 polkit/io.github.basko23.asus-power.policy /usr/share/polkit-1/actions/io.github.basko23.asus-power.policy
    sudo install -Dm644 polkit/50-asus-power-omarchy.rules /etc/polkit-1/rules.d/50-asus-power-omarchy.rules
    sudo /usr/local/bin/asus-power-omarchy snapshot-baseline || true
    sudo systemctl daemon-reload
    sudo systemctl enable asus-power-omarchy.service
    sudo systemctl restart asus-power-omarchy.service
    ;;
  disable)
    if [ -x /usr/local/bin/asus-power-omarchy ]; then
      sudo /usr/local/bin/asus-power-omarchy restore-defaults
    fi
    stop_and_verify_service
    rm -f "$HOME/.config/uwsm/env.d/80-asus-power-igpu"
    "$local_bin" integrate disable || true
    ;;
  uninstall)
    if [ -x /usr/local/bin/asus-power-omarchy ]; then
      sudo /usr/local/bin/asus-power-omarchy restore-defaults
    fi
    stop_and_verify_service --remove-deps
    if [ -x "$local_bin" ]; then
      "$local_bin" integrate disable || true
    fi
    sudo rm -f /etc/systemd/system/asus-power-omarchy.service \
      /usr/local/bin/asus-power-omarchy \
      /usr/share/polkit-1/actions/io.github.basko23.asus-power.policy \
      /etc/polkit-1/rules.d/50-asus-power-omarchy.rules
    sudo rm -rf /var/lib/asus-power-omarchy /etc/asus-power-omarchy
    sudo systemctl daemon-reload
    rm -rf "$plugin" "$local_bin" "$HOME/.config/uwsm/env.d/80-asus-power-igpu" \
      "${XDG_STATE_HOME:-$HOME/.local/state}/asus-power-omarchy" \
      "${XDG_DATA_HOME:-$HOME/.local/share}/asus-power-omarchy" \
      "${XDG_RUNTIME_DIR:-/tmp}/asus-power-aura-caps.json" \
      "${XDG_RUNTIME_DIR:-/tmp}/asus-power-cpu.stat" \
      "${XDG_RUNTIME_DIR:-/tmp}/asus-power-gpu-idle.ts"
    if command -v omarchy-restart-shell >/dev/null 2>&1; then
      omarchy-restart-shell >/dev/null 2>&1 || true
    fi
    ;;
  *)
    printf 'Usage: %s [install|user|system|disable|uninstall]\n' "$0" >&2
    exit 2
    ;;
esac
