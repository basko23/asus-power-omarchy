function tooltipText(text) {
  return String(text ?? "").replace(/[<>&]/g, "")
}

function icon(mode) {
  return mode?.icon || ["󰾅", "", "󰌪"][mode?.base ?? 0] || "󰓅"
}

function baseName(base) {
  return ["Balanced", "Turbo", "Silent"][base] ?? "Balanced"
}

function hint(strings, mode) {
  const keys = ["hintModeBalanced", "hintModeTurbo", "hintModeSilent", "hintModeExtraSilent"]
  return keys[mode.id] ? strings.t(keys[mode.id]) : strings.t("hintModeCustom").arg(baseName(mode.base))
}

function columns(count, available, iconsOnly) {
  const maxColumns = iconsOnly ? 5 : count === 4 ? 2 : 3
  const limit = Math.max(1, Math.min(available, maxColumns))
  return count > 0 ? Math.ceil(count / Math.ceil(count / limit)) : 1
}
