import QtQuick
import Quickshell
import qs.Commons
import qs.Ui
import "ui"
import "ui/ModeUi.js" as ModeUi

ShellRoot {
  id: test
  property int step: 0
  property var command: []
  readonly property var modes: ["Balanced", "Turbo", "Silent", "Extra Silent",
    "Производительный режим для долгих игр", "Work", "Travel"]
    .map((name, id) => ({ id, name, builtin: id < 4, base: id % 3 }))

  Translations { id: tr; directory: Qt.resolvedUrl("ui/i18n") }
  FloatingWindow {
    implicitWidth: editor.width
    implicitHeight: Style.space(690)
    ModeEditor {
      id: editor
      width: Style.space(485)
      strings: tr
      hardware: ({ laptop: {} })
      section: "power"
      writable: true
      iconOnlyModes: test.step % 3 === 1
      selectedMode: test.step < 3 ? 0 : 4
      catalog: ({ mode: selectedMode, modes: test.modes.slice(0, test.step < 3 ? 4 : 7) })
      detail: ({
        id: 4, mode: { name: test.modes[4].name, base: 1, gpu_mode: "eco",
          ppt: {}, nv: {}, ppt_battery: { ppt_pl1_spl: 18 } },
        attrs: { ppt_pl1_spl: { min: 15, max: 35, current: 25 },
          nv_temp_target: { min: 60, max: 85, current: 80 } }
      })
      onCommand: args => test.command = args
    }
  }

  function check(ok, message) {
    if (!ok) throw new Error("step " + step + " - " + message)
  }
  function find(item, match) {
    if (match(item)) return item
    for (const child of item.children) {
      const found = find(child, match)
      if (found) return found
    }
  }
  function checkGrid() {
    const grid = find(editor, item => item instanceof ModeGrid)
    const cells = grid.children.filter(item => item.modelData !== undefined)
    const compact = editor.iconOnlyModes
    const near = (a, b) => Math.abs(a - b) <= 1
    check(cells.length === (step < 3 ? 4 : 7), "mode count")
    check(grid.columns === (compact ? 4 : step < 3 ? 2 : 3), "column count " + grid.columns)
    cells.forEach((cell, i) => {
      const glyph = cell.children.find(item => item instanceof OpticalGlyph)
      const label = cell.children.find(item => item.text === cell.modelData.name)
      const col = i % grid.columns
      check(near(cell.width, cells[0].width) && near(cell.x, cells[col].x), "column " + i)
      if (col) check(near(cell.x, cells[i - 1].x + cells[i - 1].width + grid.columnSpacing), "gap " + i)
      const above = cells[i - grid.columns]
      if (above) check(near(cell.y, above.y + above.height + grid.rowSpacing), "row " + i)
      check(near(glyph.y + glyph.height / 2, cell.height / 2), "vertical alignment " + i)
      check(near(glyph.x, compact ? (cell.width - glyph.width) / 2 : Style.spacing.lg), "icon " + i)
      check(label.visible !== compact, "label " + i)
      if (i === editor.selectedMode) {
        const dot = cell.children.find(item => item instanceof Rectangle && item.width < cell.width)
        check(dot && dot.visible && dot.width > 0 && dot.width === dot.height, "active dot")
        check(dot.x + dot.width < cell.width && dot.y > 0, "indicator padding")
        if (!compact && i === 4) check(label.truncated && label.x + label.width < dot.x, "long name")
      }
    })
  }
  function checkEditor() {
    check(ModeUi.tooltipText("<b>test</b>&") === "btest/b", "tooltip markup")
    editor.stage("name", " ")
    editor.submit()
    check(!editor.canSubmit && !command.length, "empty name")
    editor.discard()
    editor.stage("icon", "󰖔")
    editor.submit()
    check(command[0] === "mode-update" && command[1] === 4, "update command")
    const saved = JSON.parse(command[2])
    check(saved.icon === "󰖔" && saved.ppt_battery.ppt_pl1_spl === 18, "battery override")
    check(!Object.keys(saved.ppt).length && !Object.keys(saved.nv).length, "unexpected limits")
    const gpu = find(editor, item => item instanceof BoundDropdown && item.label === tr.t("gpuMode"))
    gpu.value = "standard" // Omarchy's Dropdown sets value before emitting changed.
    gpu.changed("standard")
    check(editor.mode.gpu_mode === "standard" && gpu.value === "standard", "GPU choice")
    editor.discard()
    check(!editor.dirty && gpu.value === "eco" && !editor.mode.icon, "discard")
    editor.togglePowerLimits()
    editor.submit()
    const limits = JSON.parse(command[2])
    check(limits.power_apply && limits.ppt.ppt_pl1_spl === 25, "explicit power limits")
    check(limits.ppt_battery.ppt_pl1_spl === 18 && !Object.keys(limits.nv).length, "unrelated limits")
  }
  Timer {
    interval: 60
    running: true
    repeat: true
    onTriggered: {
      try {
        test.checkGrid()
        if (test.step < 5) { test.step++; return }
        test.checkEditor()
        console.log("UI checks passed")
      } catch (error) {
        console.error(error, error.stack)
      }
      Qt.quit()
    }
  }
}
