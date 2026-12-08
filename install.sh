#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
binary="$PWD/target/release/asus-power-omarchy"
local_bin="$HOME/.local/bin/asus-power-omarchy"
plugin="$HOME/.config/omarchy/plugins/io.github.basko23.asus-power"

case "${1:-user}" in
  user)
    if [[ "${ASUS_POWER_PREBUILT:-0}" != "1" || ! -x "$binary" ]]; then
      cargo build --release --locked
    fi
    install -Dm755 "$binary" "$local_bin"
    for file in manifest.json Panel.qml LimitRow.qml FanCurve.qml ModeEditor.qml InlineChoices.qml SectionCard.qml InfoHint.qml LaptopHero.qml i18n/en.json i18n/ru.json; do
      install -Dm644 "$file" "$plugin/$file"
    done
    omarchy plugin validate "$plugin"
    "$local_bin" integrate enable
    ;;
  system)
    test -x "$binary"
    sudo install -Dm755 "$binary" /usr/local/bin/asus-power-omarchy
    sudo install -Dm644 asus-power-omarchy.service /etc/systemd/system/asus-power-omarchy.service
    sudo install -Dm644 polkit/io.github.basko23.asus-power.policy /usr/share/polkit-1/actions/io.github.basko23.asus-power.policy
    sudo install -Dm644 polkit/50-asus-power-omarchy.rules /etc/polkit-1/rules.d/50-asus-power-omarchy.rules
    sudo /usr/local/bin/asus-power-omarchy snapshot-baseline || true
    sudo systemctl daemon-reload
    sudo systemctl enable --now asus-power-omarchy.service
    ;;
  disable)
    if [ -x /usr/local/bin/asus-power-omarchy ]; then
      sudo /usr/local/bin/asus-power-omarchy restore-defaults || true
    fi
    if systemctl is-active --quiet asus-power-omarchy.service || systemctl is-enabled --quiet asus-power-omarchy.service; then
      sudo systemctl disable --now asus-power-omarchy.service
    fi
    rm -f "$HOME/.config/uwsm/env.d/80-asus-power-igpu"
    "$local_bin" integrate disable || true
    ;;
  uninstall)
    if [ -x /usr/local/bin/asus-power-omarchy ]; then
      sudo /usr/local/bin/asus-power-omarchy restore-defaults --remove-deps || true
    fi
    if systemctl is-active --quiet asus-power-omarchy.service || systemctl is-enabled --quiet asus-power-omarchy.service; then
      sudo systemctl disable --now asus-power-omarchy.service
    fi
    if [ -x "$local_bin" ]; then
      "$local_bin" integrate disable || true
    fi
    sudo rm -f /etc/systemd/system/asus-power-omarchy.service \
      /usr/local/bin/asus-power-omarchy \
      /usr/share/polkit-1/actions/io.github.basko23.asus-power.policy \
      /etc/polkit-1/rules.d/50-asus-power-omarchy.rules
    sudo rm -rf /var/lib/asus-power-omarchy
    sudo systemctl daemon-reload
    rm -rf "$plugin" "$local_bin" "$HOME/.config/uwsm/env.d/80-asus-power-igpu" \
      "${XDG_RUNTIME_DIR:-/tmp}/asus-power-aura-caps.json" \
      "$HOME/.local/share/asus-power-omarchy"
    if command -v omarchy-restart-shell >/dev/null 2>&1; then
      omarchy-restart-shell >/dev/null 2>&1 || true
    fi
    ;;
  *)
    printf 'Usage: %s [user|system|disable|uninstall]\n' "$0" >&2
    exit 2
    ;;
esac
