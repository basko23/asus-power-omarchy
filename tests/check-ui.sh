#!/usr/bin/env bash
set -euo pipefail

# Exercise the QML components without loading Panel.qml or starting any helpers.
cd "$(dirname "$0")/.."
work=$(mktemp -d /tmp/asus-ui.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/config/ui" "$work/runtime"
ln -s "${OMARCHY_PATH:-/usr/share/omarchy}"/shell/{Commons,Ui,services,plugins} "$work/config/"
ln -s "$PWD"/*.qml "$PWD"/*.js "$PWD/i18n" "$work/config/ui/"
cp tests/check-ui.qml "$work/config/shell.qml"

export XDG_RUNTIME_DIR="$work/runtime" QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
export QT_QPA_PLATFORMTHEME= QT_STYLE_OVERRIDE= QML_DISABLE_DISK_CACHE=1
if ! timeout 15s quickshell -p "$work/config" --no-color >"$work/log" 2>&1 ||
   ! grep -F 'UI checks passed' "$work/log"; then
  cat "$work/log" >&2
  exit 1
fi
