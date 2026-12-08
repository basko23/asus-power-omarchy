import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Column {
  id: root
  required property var catalog
  required property var detail
  required property var hardware
  property string section: "fans"
  property string powerGroup: "ppt"
  property int selectedMode: 0
  property bool writable: false
  property bool busy: false
  property var draft: null
  property var stagedCurves: ({})
  readonly property bool dirty: draft !== null
  readonly property var mode: draft ?? detail?.mode ?? ({})
  readonly property var attrs: detail?.attrs ?? ({})
  readonly property var curves: detail?.curves ?? ({})
  readonly property var safety: detail?.safety ?? ({})
  readonly property bool builtin: selectedMode < 3
  readonly property bool hasMode: detail?.id === selectedMode
  readonly property bool editable: hasMode && !builtin && !busy && writable

  signal selectMode(int mode)
  signal command(var args, bool privileged)

  spacing: Style.spacing.lg

  onDetailChanged: {
    draft = null
    stagedCurves = ({})
    if (renameField) renameField.text = detail?.mode?.name ?? ""
  }

  onSelectedModeChanged: if (newName) newName.clear()

  function addMode() {
    if (addButton.enabled)
      root.command(["mode-add", root.selectedMode, newName.text.trim()], true)
  }

  function stage(key, value) {
    if (!root.editable) return
    const next = Object.assign({}, root.mode)
    next[key] = value
    root.draft = next
  }

  function stagePower(name, value) {
    const group = name.startsWith("nv_") ? "nv" : root.powerGroup
    const values = Object.assign({}, root.mode[group] ?? {})
    values[name] = value
    root.stage(group, values)
  }

  function stageCurve(fan, value) {
    if (!root.editable) return
    const next = Object.assign({}, root.stagedCurves)
    next[fan] = value
    root.stagedCurves = next
    root.stage("fan_" + fan, value)
  }

  function bounded(value, limit) {
    return Math.max(limit.min, Math.min(limit.max, value))
  }

  function limits(name) {
    const limit = attrs[name]
    if (!limit) return null
    const group = name.startsWith("nv_") ? "nv" : root.powerGroup
    const fallback = group === "ppt_battery" ? mode.ppt?.[name] : undefined
    const values = mode[group]
    return { min: limit.min, max: limit.max, current: root.bounded(values?.[name] ?? fallback ?? limit.current, limit) }
  }

  function submit() {
    if (!root.dirty || !root.editable) return
    const next = Object.assign({}, root.draft, {
      ppt: ({}),
      ppt_battery: ({}),
      nv: ({})
    })
    for (const attr of Object.keys(root.attrs)) {
      const group = attr.startsWith("nv_") ? "nv" : "ppt"
      const limit = root.attrs[attr]
      next[group][attr] = root.bounded(root.draft[group]?.[attr] ?? limit.current, limit)
      if (group === "ppt" && root.draft.ppt_battery?.[attr] != null) {
        next.ppt_battery[attr] = root.bounded(root.draft.ppt_battery[attr], limit)
      }
    }
    if (next.cpu_temp != null) {
      next.cpu_temp = next.cpu_temp === 96 ? null
        : root.bounded(next.cpu_temp, { min: root.safety.cpu_temp_min, max: root.safety.cpu_temp_max })
    }
    if (next.cpu_temp_floor_w != null && root.attrs.ppt_pl1_spl)
      next.cpu_temp_floor_w = root.bounded(next.cpu_temp_floor_w, root.attrs.ppt_pl1_spl)
    root.command(["mode-update", root.selectedMode, JSON.stringify(next)], true)
  }

  component Title: Text {
    width: parent.width
    topPadding: Style.spacing.sm
    color: Commons.Color.popups.text
    font.family: Style.font.family
    font.pixelSize: Style.font.subtitle
    font.bold: true
    textFormat: Text.PlainText
  }

  Title { text: "Performance modes" }

  Flow {
    width: parent.width
    spacing: Style.spacing.sm
    Repeater {
      model: root.catalog?.modes ?? []
      delegate: Button {
        required property var modelData
        text: modelData.name
        selected: modelData.id === root.selectedMode
        bordered: true
        focusable: true
        enabled: !root.busy
        onClicked: root.selectMode(modelData.id)
      }
    }
  }

  Text {
    width: parent.width
    visible: root.hasMode && root.builtin
    text: "Built-in mode is read-only. Add a named copy to customize it."
    textFormat: Text.PlainText
    wrapMode: Text.Wrap
    color: Commons.Color.popups.text
    font.family: Style.font.family
    font.pixelSize: Style.font.body
  }

  RowLayout {
    width: parent.width
    visible: root.hasMode
    spacing: Style.spacing.sm
    TextField {
      id: newName
      Layout.fillWidth: true
      placeholderText: "New mode name"
      Accessible.name: placeholderText
      maximumLength: 40
      enabled: root.writable && !root.busy && !root.dirty
      onAccepted: root.addMode()
    }
    Button {
      id: addButton
      text: "Add copy"
      bordered: true
      focusable: true
      enabled: newName.enabled && newName.text.trim() !== ""
      onClicked: root.addMode()
    }
  }

  RowLayout {
    width: parent.width
    visible: root.hasMode && !root.builtin
    spacing: Style.spacing.sm
    TextField {
      id: renameField
      Layout.fillWidth: true
      text: root.detail?.mode?.name ?? ""
      Accessible.name: "Rename mode"
      placeholderText: "Mode name"
      maximumLength: 40
      enabled: root.editable
      onTextEdited: if (text.trim() !== "") root.stage("name", text.trim())
    }
    Button {
      text: "Delete mode"
      bordered: true
      focusable: true
      enabled: root.editable
      onClicked: root.command(["mode-remove", root.selectedMode], true)
    }
  }

  Column {
    width: parent.width
    visible: root.section === "fans"
    spacing: Style.spacing.lg

    PanelSeparator { width: parent.width }
    Title { text: "Fan curves" }

    Repeater {
      model: root.hardware.laptop?.fans ?? []
      delegate: FanCurve {
        required property string modelData
        width: root.width
        title: modelData === "mid" ? "Mid fan" : modelData.toUpperCase() + " fan"
        curve: root.stagedCurves[modelData] ?? root.curves[modelData]
        safety: root.safety
        lineColor: modelData === "cpu" ? Commons.Color.accent
          : modelData === "gpu" ? Commons.Color.popups.text : Commons.Color.urgent
        enabled: root.editable
        onChanged: curve => root.stageCurve(modelData, curve)
      }
    }

    Row {
      spacing: Style.spacing.md
      visible: (root.hardware.laptop?.fans?.length ?? 0) > 0
      Button {
        text: "Apply custom fan curves"
        selected: root.mode.fans_apply === true
        bordered: true
        focusable: true
        enabled: root.editable
        onClicked: root.stage("fans_apply", !root.mode.fans_apply)
      }
      Button {
        text: "Factory curve"
        bordered: true
        focusable: true
        enabled: root.editable
        onClicked: root.command(["mode-factory", root.selectedMode, "firmware"], true)
      }
    }
  }

  Column {
    width: parent.width
    visible: root.section === "power"
    spacing: Style.spacing.lg

    PanelSeparator { width: parent.width }
    Title { text: "CPU and GPU limits" }
    Text {
      width: parent.width
      visible: root.hardware.thermal_status != null
      textFormat: Text.PlainText
      text: {
        const t = root.hardware.thermal_status
        if (!t) return ""
        if (t.error) return t.error
        const control = t.control === "smu-bridge" ? "SMU temperature ceiling" : "Power feedback"
        return control + "  ·  " + t.target + " °C"
          + (t.state === "limited" ? "  ·  At power floor" : "")
          + (t.stage > 0 ? "  ·  Stage " + t.stage + "/" + t.stage_max : "")
      }
      color: root.hardware.thermal_status?.error ? Commons.Color.urgent : Commons.Color.popups.text
      font.family: Style.font.family
      font.pixelSize: Style.font.body
      wrapMode: Text.Wrap
    }


    Title { text: "CPU boost" }
    InlineChoices {
      width: parent.width
      enabled: root.editable
      value: root.mode.cpu_boost ?? "default"
      options: [
        { value: "default", label: "Default" },
        { value: "disabled", label: "Off" },
        { value: "efficient", label: "Efficient" },
        { value: "balanced", label: "Balanced" },
        { value: "aggressive", label: "Aggressive" },
        { value: "max", label: "Maximum" }
      ].filter(option => root.mode.cpu_governor !== "performance" || ["default", "disabled"].includes(option.value))
      onChosen: choice => root.stage("cpu_boost", choice)
    }

    Title { text: "CPU governor" }
    InlineChoices {
      width: parent.width
      enabled: root.editable
      value: root.mode.cpu_governor ?? "default"
      options: [
        { value: "default", label: "Default" },
        { value: "powersave", label: "Power saver" },
        { value: "performance", label: "Performance" }
      ].filter(option => option.value === "default" || (root.hardware.governors ?? []).includes(option.value))
      onChosen: choice => root.stage("cpu_governor", choice)
    }

    PanelSeparator { width: parent.width }
    LimitRow {
      width: parent.width
      label: "CPU temperature target"
      unit: "°C"
      hasCurrent: (root.mode.cpu_temp ?? 96) < 96
      unsetLabel: "Default"
      limits: root.attrs.ppt_pl1_spl && root.safety.cpu_temp_min != null ? {
        min: root.safety.cpu_temp_min, max: root.safety.cpu_temp_max,
        current: hasCurrent ? Math.min(root.mode.cpu_temp, root.safety.cpu_temp_max)
          : Math.round((root.safety.cpu_temp_min + root.safety.cpu_temp_max) / 2)
      } : null
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stage("cpu_temp", value)
    }
    Button {
      visible: root.mode.cpu_temp != null && root.mode.cpu_temp !== 96
      text: "Restore default temperature target"
      bordered: true
      focusable: true
      enabled: root.editable
      onClicked: root.stage("cpu_temp", null)
    }
    LimitRow {
      width: parent.width
      label: "Sustained power floor"
      unit: "W"
      hasCurrent: root.mode.cpu_temp_floor_w != null
      unsetLabel: "Off"
      limits: root.attrs.ppt_pl1_spl ? { min: root.attrs.ppt_pl1_spl.min, max: root.attrs.ppt_pl1_spl.max,
        current: root.bounded(root.mode.cpu_temp_floor_w ?? root.attrs.ppt_pl1_spl.min, root.attrs.ppt_pl1_spl) } : null
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stage("cpu_temp_floor_w", value === root.attrs.ppt_pl1_spl.min ? null : value)
    }
    LimitRow {
      width: parent.width
      label: "GPU temperature target"
      unit: "°C"
      limits: root.limits("nv_temp_target")
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stagePower("nv_temp_target", value)
    }

    PanelSeparator { width: parent.width }

    Button {
      text: "Apply power limits"
      selected: root.mode.power_apply === true
      bordered: true
      focusable: true
      enabled: root.editable
      onClicked: root.stage("power_apply", !root.mode.power_apply)
    }
    InlineChoices {
      width: parent.width
      enabled: root.editable && root.mode.power_apply === true
      value: root.powerGroup
      options: [
        { value: "ppt", label: "Plugged in (AC)" },
        { value: "ppt_battery", label: "On battery" }
      ]
      onChosen: choice => root.powerGroup = choice
    }
    Repeater {
      model: [
        ["ppt_pl1_spl", "Sustained power (SPL)"], ["ppt_pl2_sppt", "Slow power (SPPT)"],
        ["ppt_pl3_fppt", "Fast power (FPPT)"], ["ppt_apu_sppt", "APU power"],
        ["ppt_platform_sppt", "Platform power"], ["nv_dynamic_boost", "NVIDIA Dynamic Boost"]
      ]
      delegate: LimitRow {
        required property var modelData
        width: root.width
        label: modelData[1]
        unit: "W"
        limits: root.limits(modelData[0])
        writable: root.editable && root.mode.power_apply === true
        stageOnly: true
        onEdited: value => root.stagePower(modelData[0], value)
      }
    }
  }
}
