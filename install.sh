#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
binary="$PWD/target/release/asus-power-omarchy"
local_bin="$HOME/.local/bin/asus-power-omarchy"
plugin="$HOME/.config/omarchy/plugins/io.github.basko23.asus-power"

case "${1:-user}" in
  user)
    cargo build --release --locked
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
    sudo systemctl daemon-reload
    sudo systemctl enable --now asus-power-omarchy.service
    ;;
  disable)
    if systemctl is-active --quiet asus-power-omarchy.service || systemctl is-enabled --quiet asus-power-omarchy.service; then
      sudo systemctl disable --now asus-power-omarchy.service
    fi
    "$local_bin" integrate disable
    ;;
  *)
    printf 'Usage: %s [user|system|disable]\n' "$0" >&2
    exit 2
    ;;
esac
