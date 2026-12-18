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
  required property var strings
  property string section: "fans"
  property int selectedMode: 0
  property bool iconOnlyModes: false
  property bool writable: false
  property bool busy: false
  property bool draggingCurve: false
  property var draft: null
  property var stagedCurves: ({})
  readonly property bool dirty: draft !== null
  readonly property var mode: draft ?? detail?.mode ?? ({})
  readonly property var attrs: detail?.attrs ?? ({})
  readonly property var curves: detail?.curves ?? ({})
  readonly property var safety: detail?.safety ?? ({})
  readonly property bool builtin: {
    const found = (catalog?.modes ?? []).find(m => m.id === selectedMode)
    return found ? found.builtin === true : selectedMode < 4
  }
  readonly property bool hasMode: detail?.id === selectedMode
  readonly property bool editable: hasMode && !builtin && !busy && writable

  signal selectMode(int mode)
  signal command(var args, bool privileged)

  spacing: Style.spacing.lg

  function t(key) { return strings ? strings.t(key) : key }
  function showHint(title, body, owner) {
    let host = owner ? owner.parent : null
    while (host && typeof host.setHint !== "function") host = host.parent
    if (host) host.setHint(title, body, owner)
  }
  function hideHint(owner) {
    let host = owner ? owner.parent : null
    while (host && typeof host.clearHint !== "function") host = host.parent
    if (host) host.clearHint(owner)
  }
  function baseName(base) {
    return ["Balanced", "Turbo", "Silent"][base ?? 0] ?? "Balanced"
  }
  function effectiveBoost(m) {
    if (m?.cpu_boost) return m.cpu_boost
    if (root.builtin) {
      if (m?.base === 2) return "efficient"
      if (m?.base === 1) return "max"
      return "balanced"
    }
    return "default"
  }
  function effectiveGovernor(m) {
    if (m?.cpu_governor) return m.cpu_governor
    if (root.builtin && (root.hardware.governors ?? []).includes("powersave")) return "powersave"
    return "default"
  }
  function modeHint(m) {
    if (!m) return t("hintPerformanceModes")
    if (m.id === 3) return t("hintModeExtraSilent")
    if (m.id === 2) return t("hintModeSilent")
    if (m.id === 0) return t("hintModeBalanced")
    if (m.id === 1) return t("hintModeTurbo")
    return t("hintModeCustom").arg(baseName(m.base))
  }
  function modeIcon(m) {
    if (m?.icon) return m.icon
    return ["󰾅", "", "󰌪"][m?.base ?? 0] ?? "󰓅"
  }
  readonly property var iconChoices: ["󰌪", "󰾅", "", "󰓅", "󰈸", "󰖔", "󰊗", "󰣆", "󰒋", "󰚥"]

  function discard() {
    draft = null
    stagedCurves = ({})
    if (renameField) renameField.text = detail?.mode?.name ?? ""
  }

  onDetailChanged: discard()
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
    const group = name.startsWith("nv_") ? "nv" : "ppt"
    const values = Object.assign({}, root.mode[group] ?? {})
    values[name] = value
    root.stage(group, values)
    if (name !== "nv_temp_target" && root.mode.power_apply !== true) {
      root.stage("power_apply", true)
    }
  }

  function stageCurve(fan, value) {
    if (!root.editable) return
    const next = Object.assign({}, root.stagedCurves)
    next[fan] = value
    root.stagedCurves = next
    root.stage("fan_" + fan, value)
    if (root.mode.fans_apply !== true) root.stage("fans_apply", true)
  }

  function bounded(value, limit) {
    return Math.max(limit.min, Math.min(limit.max, value))
  }

  function stockPowerApprox(name, base, limit) {
    if (!limit) return 0
    if (name === "ppt_pl1_spl") {
      if (base === 2) return root.bounded(Math.round(limit.current * 0.72), limit)
      if (base === 1) return root.bounded(Math.round(limit.current * 1.3), limit)
      return root.bounded(limit.current, limit)
    }
    if (base === 2) return limit.min
    if (base === 1) return limit.max
    return root.bounded(Math.round((limit.min + limit.max) / 2), limit)
  }
  function stockTempApprox(base) {
    if (base === 2) return 90
    if (base === 1) return 95
    return 94
  }
  function limits(name) {
    const limit = attrs[name]
    if (!limit) return null
    const group = name.startsWith("nv_") ? "nv" : "ppt"
    const values = mode[group]
    if (name !== "nv_temp_target" && root.mode.power_apply !== true) {
      return { min: limit.min, max: limit.max, current: root.stockPowerApprox(name, root.mode.base, limit) }
    }
    return { min: limit.min, max: limit.max, current: root.bounded(values?.[name] ?? limit.current, limit) }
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
    }
    if (next.cpu_temp != null) {
      next.cpu_temp = next.cpu_temp === 96 ? null
        : root.bounded(next.cpu_temp, { min: root.safety.cpu_temp_min, max: root.safety.cpu_temp_max })
    }
    if (next.cpu_temp_floor_w != null && root.attrs.ppt_pl1_spl)
      next.cpu_temp_floor_w = root.bounded(next.cpu_temp_floor_w, root.attrs.ppt_pl1_spl)
    root.command(["mode-update", root.selectedMode, JSON.stringify(next)], true)
  }

  // ===================== MODE SELECTOR CARD =====================
  SectionCard {
    width: parent.width
    icon: "󰓅"
    title: root.t("performanceModes")
    hint: root.t("hintPerformanceModes")

    headerRight: [
      Rectangle {
        readonly property var activeModeObj: (root.catalog?.modes ?? []).find(m => m.id === root.catalog?.mode)
        visible: activeModeObj != null
        anchors.verticalCenter: parent.verticalCenter
        implicitWidth: activePillRow.implicitWidth + Style.space(10)
        implicitHeight: Style.space(20)
        radius: Math.max(2, Style.cornerRadius - 2)
        color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.16)
        border.width: 1
        border.color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.45)

        Row {
          id: activePillRow
          anchors.centerIn: parent
          spacing: Style.space(5)

          Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: Style.space(6)
            height: Style.space(6)
            radius: width / 2
            color: Commons.Color.accent
          }
          Text {
            anchors.verticalCenter: parent.verticalCenter
            text: parent.parent.activeModeObj?.name ?? ""
            textFormat: Text.PlainText
            color: Commons.Color.accent
            font.family: Style.font.family
            font.pixelSize: Style.font.caption
            font.bold: true
          }
        }
      }
    ]

    GridLayout {
      width: parent.width
      columns: {
        const count = (root.catalog?.modes ?? []).length
        if (root.iconOnlyModes) return Math.min(5, Math.max(1, count))
        return count === 4 ? 2 : Math.min(3, Math.max(1, count))
      }
      columnSpacing: Style.spacing.xs
      rowSpacing: Style.spacing.xs
      Repeater {
        model: root.catalog?.modes ?? []
        delegate: Button {
          id: edModeBtn
          required property var modelData
          readonly property bool isRunning: modelData.id === root.catalog?.mode
          Layout.fillWidth: true
          Layout.preferredWidth: 1
          implicitHeight: Style.space(30)
          fontSize: root.iconOnlyModes ? Style.font.body : Style.font.bodySmall
          text: root.iconOnlyModes ? root.modeIcon(modelData) : (root.modeIcon(modelData) + "  " + modelData.name)
          selected: modelData.id === root.selectedMode
          bordered: true
          focusable: true
          enabled: !root.busy
          onClicked: root.selectMode(modelData.id)

          Rectangle {
            visible: edModeBtn.isRunning
            anchors.fill: parent
            radius: Style.cornerRadius
            color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, edModeBtn.selected ? 0.14 : 0.10)
            border.width: 1
            border.color: Commons.Color.accent
          }
          Rectangle {
            visible: edModeBtn.isRunning
            width: Style.space(6)
            height: Style.space(6)
            radius: width / 2
            color: Commons.Color.accent
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.topMargin: Style.space(4)
            anchors.rightMargin: Style.space(4)
          }

          HoverHandler {
            onHoveredChanged: {
              if (hovered) root.showHint(modelData.name, root.modeHint(modelData), edModeBtn)
              else root.hideHint(edModeBtn)
            }
          }
        }
      }
    }

    Text {
      width: parent.width
      visible: root.hasMode && root.builtin
      text: root.t("builtinReadOnly")
      textFormat: Text.PlainText
      wrapMode: Text.Wrap
      color: Commons.Color.popups.text
      opacity: 0.72
      font.family: Style.font.family
      font.pixelSize: Style.font.bodySmall
    }

    RowLayout {
      width: parent.width
      visible: root.hasMode
      spacing: Style.spacing.sm
      TextField {
        id: newName
        Layout.fillWidth: true
        placeholderText: root.t("newModeName")
        Accessible.name: placeholderText
        maximumLength: 40
        enabled: root.writable && !root.busy && !root.dirty
        onAccepted: root.addMode()
      }
      Button {
        id: addButton
        text: root.t("addCopy")
        implicitHeight: Style.space(28)
        fontSize: Style.font.bodySmall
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
        Accessible.name: root.t("renameMode")
        placeholderText: root.t("modeName")
        maximumLength: 40
        enabled: root.editable
        onTextEdited: if (text.trim() !== "") root.stage("name", text.trim())
      }
      PanelActionButton {
        iconText: "󰆴"
        tooltipText: root.t("deleteMode")
        bordered: true
        focusable: true
        enabled: root.editable
        onClicked: root.command(["mode-remove", root.selectedMode], true)
      }
    }

    RowLayout {
      id: iconPickerRow
      width: parent.width
      visible: root.hasMode && !root.builtin
      spacing: Style.spacing.xs

      HoverHandler {
        onHoveredChanged: {
          if (hovered) root.showHint(root.t("modeName"), root.t("hintModeIcon"), iconPickerRow)
          else root.hideHint(iconPickerRow)
        }
      }

      Repeater {
        model: root.iconChoices
        delegate: Rectangle {
          required property string modelData
          readonly property bool active: (root.mode.icon ?? root.modeIcon(root.mode)) === modelData
          Layout.fillWidth: true
          Layout.preferredWidth: 1
          implicitHeight: Style.space(26)
          radius: Style.cornerRadius
          color: active
            ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.22)
            : (icMouse.containsMouse ? Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.08) : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.04))
          border.width: 1
          border.color: active ? Commons.Color.accent : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.14)

          Text {
            anchors.centerIn: parent
            text: modelData
            textFormat: Text.PlainText
            color: active ? Commons.Color.accent : Commons.Color.popups.text
            opacity: active ? 1.0 : 0.78
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }
          MouseArea {
            id: icMouse
            anchors.fill: parent
            hoverEnabled: true
            enabled: root.editable
            cursorShape: root.editable ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: root.stage("icon", modelData)
          }
        }
      }
    }

    RowLayout {
      width: parent.width
      visible: root.hasMode && !root.builtin
      spacing: Style.spacing.sm

      Row {
        Layout.fillWidth: true
        spacing: Style.spacing.xs

        Text {
          anchors.verticalCenter: parent.verticalCenter
          text: root.t("baseBiosProfile")
          textFormat: Text.PlainText
          color: Commons.Color.popups.text
          opacity: 0.85
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }
        InfoHint {
          anchors.verticalCenter: parent.verticalCenter
          title: root.t("baseBiosProfile")
          hint: root.t("hintBaseBiosProfile")
        }
      }

      Rectangle {
        implicitWidth: baseBadgeText.implicitWidth + Style.space(14)
        implicitHeight: Style.space(24)
        radius: Style.cornerRadius
        color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.14)
        border.width: 1
        border.color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.38)

        Text {
          id: baseBadgeText
          anchors.centerIn: parent
          text: root.baseName(root.mode.base)
          textFormat: Text.PlainText
          color: Commons.Color.accent
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.bold: true
        }
      }
    }
  }

  // ===================== FANS CARD =====================
  SectionCard {
    width: parent.width
    visible: root.section === "fans" && (root.hardware.laptop?.fans?.length ?? 0) > 0
    icon: "󰈐"
    title: root.t("fanControl")
    hint: root.t("hintFanControl")

    headerRight: [
      ToggleSwitch {
        id: fansApplyToggle
        anchors.verticalCenter: parent.verticalCenter
        checked: root.mode.fans_apply === true
        enabled: root.editable
        opacity: enabled ? 1 : 0.45
        foreground: Commons.Color.popups.text
        trackHeight: 18
        onToggled: if (root.editable) root.stage("fans_apply", !root.mode.fans_apply)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("applyCustomFans"), root.t("hintApplyCustomFans"), fansApplyToggle)
            else root.hideHint(fansApplyToggle)
          }
        }
      },
      PanelActionButton {
        anchors.verticalCenter: parent.verticalCenter
        iconText: "󰑐"
        tooltipText: root.t("factoryCurve")
        bordered: true
        focusable: true
        enabled: root.editable
        onClicked: root.command(["mode-factory", root.selectedMode, "firmware"], true)
      }
    ]

    RowLayout {
      visible: root.editable
      width: parent.width
      spacing: Style.spacing.xs

      Text {
        text: root.t("fanPresetLabel")
        textFormat: Text.PlainText
        color: Commons.Color.popups.text
        opacity: 0.72
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
      }

      Repeater {
        model: [
          { base: 2, label: "Silent" },
          { base: 0, label: "Balanced" },
          { base: 1, label: "Turbo" }
        ]
        delegate: Button {
          required property var modelData
          Layout.fillWidth: true
          implicitHeight: Style.space(26)
          fontSize: Style.font.caption
          text: modelData.label
          bordered: true
          focusable: true
          enabled: root.editable
          onClicked: root.command(["mode-factory", root.selectedMode, "base", modelData.base], true)
        }
      }
    }

    Repeater {
      model: root.hardware.laptop?.fans ?? []
      delegate: FanCurve {
        required property string modelData
        width: parent.width
        title: modelData === "mid" ? root.t("midFanLabel")
          : modelData === "gpu" ? root.t("gpuFanLabel") : root.t("cpuFanLabel")
        curve: root.stagedCurves[modelData] ?? root.curves[modelData]
        safety: root.safety
        lineColor: modelData === "cpu" ? Commons.Color.accent
          : modelData === "gpu" ? Commons.Color.popups.text : Commons.Color.urgent
        enabled: root.editable
        onDraggingChangedByUser: active => root.draggingCurve = active
        onChanged: curve => root.stageCurve(modelData, curve)
      }
    }
  }

  // ===================== CPU POLICY & THERMAL CARD =====================
  SectionCard {
    width: parent.width
    visible: root.section === "power"
    icon: "󰍛"
    title: root.t("cpuTuning")
    hint: root.t("hintCpuTuning")

    Rectangle {
      width: parent.width
      visible: root.hardware.thermal_status != null
      implicitHeight: thermalText.implicitHeight + Style.spacing.sm * 2
      radius: Style.cornerRadius
      color: Style.selectedFillFor(Commons.Color.popups.text,
        root.hardware.thermal_status?.error ? Commons.Color.urgent : Commons.Color.accent)
      border.width: 1
      border.color: root.hardware.thermal_status?.error
        ? Commons.Color.urgent : Commons.Color.popups.border

      Text {
        id: thermalText
        anchors.fill: parent
        anchors.margins: Style.spacing.sm
        textFormat: Text.PlainText
        text: {
          const t = root.hardware.thermal_status
          if (!t) return ""
          if (t.error) return t.error
          const control = t.control === "smu-bridge" ? root.t("smuCeiling") : root.t("powerFeedback")
          return control + "  ·  " + Commons.I18n.formatNumber(t.target, 0) + " °C"
            + (t.state === "limited" ? "  ·  " + root.t("atPowerFloor") : "")
            + (t.stage > 0 ? "  ·  " + root.t("thermalStage").arg(t.stage).arg(t.stage_max) : "")
        }
        color: root.hardware.thermal_status?.error ? Commons.Color.urgent : Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
        wrapMode: Text.Wrap
      }
    }

    RowLayout {
      width: parent.width
      spacing: Style.spacing.sm

      Dropdown {
        id: boostDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: root.t("cpuBoost")
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.effectiveBoost(root.mode)
        options: [
          { value: "default", label: root.t("choiceDefault") },
          { value: "disabled", label: root.t("off") },
          { value: "efficient", label: root.t("boostEfficient") },
          { value: "balanced", label: root.t("balanced") },
          { value: "aggressive", label: root.t("boostAggressive") },
          { value: "max", label: root.t("boostMax") }
        ].filter(option => root.mode.cpu_governor !== "performance" || ["default", "disabled"].includes(option.value))
        onChanged: choice => root.stage("cpu_boost", choice)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("cpuBoost"), root.t("hintCpuBoost"), boostDrop)
            else root.hideHint(boostDrop)
          }
        }
      }

      Dropdown {
        id: govDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: root.t("cpuGovernor")
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.effectiveGovernor(root.mode)
        options: [
          { value: "default", label: root.t("choiceDefault") },
          { value: "powersave", label: root.t("govPowersave") },
          { value: "performance", label: root.t("govPerformance") }
        ].filter(option => option.value === "default" || (root.hardware.governors ?? []).includes(option.value))
        onChanged: choice => root.stage("cpu_governor", choice)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("cpuGovernor"), root.t("hintCpuGovernor"), govDrop)
            else root.hideHint(govDrop)
          }
        }
      }
    }

    Dropdown {
      id: aspmDrop
      width: parent.width
      rowHeight: Style.space(28)
      popupRowHeight: Style.space(26)
      label: root.t("pcieAspm")
      enabled: root.editable
      opacity: enabled ? 1 : 0.55
      value: root.mode.pcie_aspm ?? "default"
      options: [
        { value: "default", label: root.t("choiceDefault") },
        { value: "performance", label: root.t("govPerformance") },
        { value: "powersave", label: root.t("aspmPowersave") },
        { value: "powersupersave", label: root.t("aspmSuperSave") }
      ]
      onChanged: choice => root.stage("pcie_aspm", choice === "default" ? null : choice)
      HoverHandler {
        onHoveredChanged: {
          if (hovered) root.showHint(root.t("pcieAspm"), root.t("hintPcieAspm"), aspmDrop)
          else root.hideHint(aspmDrop)
        }
      }
    }

    LimitRow {
      width: parent.width
      label: root.t("thermal-target")
      hint: root.t("hintThermalTarget")
      unit: "°C"
      currentPrefix: root.t("currentValue")
      hasCurrent: (root.mode.cpu_temp ?? 96) < 96
      unsetLabel: root.builtin
        ? ("~" + Commons.I18n.formatNumber(root.stockTempApprox(root.mode.base), 0) + " °C · BIOS")
        : root.t("choiceDefault")
      limits: root.attrs.ppt_pl1_spl && root.safety.cpu_temp_min != null ? {
        min: root.safety.cpu_temp_min, max: root.safety.cpu_temp_max,
        current: hasCurrent ? Math.min(root.mode.cpu_temp, root.safety.cpu_temp_max)
          : root.stockTempApprox(root.mode.base)
      } : null
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stage("cpu_temp", value)
    }
    Button {
      visible: root.mode.cpu_temp != null && root.mode.cpu_temp !== 96
      text: root.t("restoreDefaultTemp")
      implicitHeight: Style.space(28)
      fontSize: Style.font.bodySmall
      bordered: true
      focusable: true
      enabled: root.editable
      onClicked: root.stage("cpu_temp", null)
    }
    LimitRow {
      width: parent.width
      label: root.t("sustainedFloor")
      hint: root.t("hintSustainedFloor")
      unit: "W"
      currentPrefix: root.t("currentValue")
      hasCurrent: root.mode.cpu_temp_floor_w != null
      unsetLabel: root.t("off")
      limits: root.attrs.ppt_pl1_spl ? { min: root.attrs.ppt_pl1_spl.min, max: root.attrs.ppt_pl1_spl.max,
        current: root.bounded(root.mode.cpu_temp_floor_w ?? root.attrs.ppt_pl1_spl.min, root.attrs.ppt_pl1_spl) } : null
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stage("cpu_temp_floor_w", value === root.attrs.ppt_pl1_spl.min ? null : value)
    }
    LimitRow {
      width: parent.width
      label: root.t("gpu-temperature")
      hint: root.t("hintGpuTemp")
      unit: "°C"
      currentPrefix: root.t("currentValue")
      limits: root.limits("nv_temp_target")
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stagePower("nv_temp_target", value)
    }
    LimitRow {
      width: parent.width
      visible: root.hardware.frequency != null
      label: root.t("frequency")
      hint: root.t("hintSystemCpuFreq")
      unit: "MHz"
      keyboardStep: 25
      currentPrefix: root.t("currentValue")
      hasCurrent: root.mode.cpu_freq_mhz != null
      unsetLabel: root.t("choiceDefault")
      limits: root.hardware.frequency ? {
        min: Math.ceil(root.hardware.frequency.min / 1000),
        max: Math.floor(root.hardware.frequency.max / 1000),
        current: root.bounded(
          root.mode.cpu_freq_mhz ?? Math.floor(root.hardware.frequency.max / 1000),
          { min: Math.ceil(root.hardware.frequency.min / 1000), max: Math.floor(root.hardware.frequency.max / 1000) }
        )
      } : null
      writable: root.editable
      stageOnly: true
      onEdited: value => root.stage("cpu_freq_mhz", value >= Math.floor(root.hardware.frequency.max / 1000) ? null : value)
    }
  }

  // ===================== POWER LIMITS CARD =====================
  SectionCard {
    width: parent.width
    visible: root.section === "power"
    icon: "󱐋"
    title: root.t("cpuGpuLimits")
    hint: root.t("hintPowerLimits")

    headerRight: [
      ToggleSwitch {
        id: powerApplyToggle
        anchors.verticalCenter: parent.verticalCenter
        checked: root.mode.power_apply === true
        enabled: root.editable
        opacity: enabled ? 1 : 0.45
        foreground: Commons.Color.popups.text
        trackHeight: 18
        onToggled: if (root.editable) root.stage("power_apply", !root.mode.power_apply)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("applyPowerLimits"), root.t("hintApplyPowerLimits"), powerApplyToggle)
            else root.hideHint(powerApplyToggle)
          }
        }
      }
    ]

    Repeater {
      model: [
        ["ppt_pl1_spl", root.t("pptSpl"), root.t("hintPptSpl")],
        ["ppt_pl2_sppt", root.t("pptSppt"), root.t("hintPptSppt")],
        ["ppt_pl3_fppt", root.t("pptFppt"), root.t("hintPptFppt")],
        ["ppt_apu_sppt", root.t("apu-ppt"), root.t("hintPowerLimits")],
        ["ppt_platform_sppt", root.t("platform-ppt"), root.t("hintPowerLimits")],
        ["nv_dynamic_boost", root.t("nvDynamicBoost"), root.t("hintDynamicBoost")]
      ]
      delegate: LimitRow {
        required property var modelData
        width: parent.width
        visible: root.limits(modelData[0]) != null
        opacity: root.mode.power_apply === true ? 1.0 : 0.68
        label: modelData[1]
        hint: modelData[2]
        unit: "W"
        currentPrefix: root.t("currentValue")
        hasCurrent: root.mode.power_apply === true
        unsetLabel: {
          const lim = root.limits(modelData[0])
          return lim ? ("~" + Commons.I18n.formatNumber(lim.current, 0) + " W · BIOS") : ("BIOS · " + root.baseName(root.mode.base))
        }
        limits: root.limits(modelData[0])
        writable: root.editable
        stageOnly: true
        onEdited: value => root.stagePower(modelData[0], value)
      }
    }

    LimitRow {
      width: parent.width
      visible: root.hardware.gpu_available === true
      opacity: root.mode.power_apply === true ? 1.0 : 0.68
      label: root.t("gpu-clock")
      hint: root.t("hintGpuClock")
      unit: "MHz"
      keyboardStep: 15
      currentPrefix: root.t("currentValue")
      hasCurrent: root.mode.gpu_clock_max != null
      unsetLabel: root.t("choiceDefault")
      limits: {
        const liveRange = root.hardware.gpu_live?.clock_range
        const min = liveRange?.min ?? 1050
        const max = liveRange?.max ?? 2100
        return { min: min, max: max, current: root.bounded(root.mode.gpu_clock_max ?? max, { min: min, max: max }) }
      }
      writable: root.editable
      stageOnly: true
      onEdited: value => {
        root.stage("gpu_clock_max", value)
        if (root.mode.power_apply !== true) root.stage("power_apply", true)
      }
    }

    Button {
      visible: root.mode.gpu_clock_max != null
      text: root.t("resetClock")
      implicitHeight: Style.space(28)
      fontSize: Style.font.bodySmall
      bordered: true
      focusable: true
      enabled: root.editable
      onClicked: root.stage("gpu_clock_max", null)
    }
  }

  // ===================== MODE GPU & DISPLAY BINDING CARD =====================
  SectionCard {
    width: parent.width
    visible: root.section === "power"
    icon: "󰔡"
    title: root.t("modeGpuDisplay")
    hint: root.t("hintModeGpuDisplay")

    RowLayout {
      width: parent.width
      spacing: Style.spacing.xs

      Dropdown {
        id: modeGpuDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: root.t("gpuMode")
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.mode.gpu_mode ?? ""
        options: [
          { value: "", label: root.t("keepCurrent") },
          { value: "eco", label: "Eco" },
          { value: "standard", label: "Standard" },
          { value: "optimized", label: "Optimized" },
          { value: "smart", label: "Smart" }
        ]
        onChanged: choice => root.stage("gpu_mode", choice === "" ? null : choice)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("gpuMode"), root.t("hintModeGpu"), modeGpuDrop)
            else root.hideHint(modeGpuDrop)
          }
        }
      }

      Dropdown {
        id: modeDisplayDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: root.t("display")
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.mode.display_refresh ?? ""
        options: [
          { value: "", label: root.t("keepCurrent") },
          { value: "low", label: root.t("lowHz") },
          { value: "high", label: root.t("highHz") },
          { value: "auto", label: root.t("sourceHz") }
        ]
        onChanged: choice => root.stage("display_refresh", choice === "" ? null : choice)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("display"), root.t("hintModeDisplay"), modeDisplayDrop)
            else root.hideHint(modeDisplayDrop)
          }
        }
      }

      Dropdown {
        id: modeOverdriveDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: "Overdrive"
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.mode.display_overdrive === true ? "on" : root.mode.display_overdrive === false ? "off" : ""
        options: [
          { value: "", label: root.t("keepCurrent") },
          { value: "on", label: root.t("onLabel") },
          { value: "off", label: root.t("off") }
        ]
        onChanged: choice => root.stage("display_overdrive", choice === "on" ? true : choice === "off" ? false : null)
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint("Overdrive", root.t("hintModeOverdrive"), modeOverdriveDrop)
            else root.hideHint(modeOverdriveDrop)
          }
        }
      }
    }

    RowLayout {
      visible: root.hardware?.laptop?.adaptive_backlight != null
      width: parent.width
      spacing: Style.spacing.xs

      Dropdown {
        id: modeAbmDrop
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        rowHeight: Style.space(28)
        popupRowHeight: Style.space(26)
        label: root.t("adaptiveBacklight")
        enabled: root.editable
        opacity: enabled ? 1 : 0.55
        value: root.mode.display_abm != null ? String(root.mode.display_abm) : ""
        options: [
          { value: "", label: root.t("keepCurrent") },
          { value: "0", label: root.t("off") },
          { value: "1", label: root.t("abmMin") },
          { value: "2", label: root.t("abmModerate") },
          { value: "3", label: root.t("abmHigh") },
          { value: "4", label: root.t("abmMax") }
        ]
        onChanged: choice => root.stage("display_abm", choice === "" ? null : Number(choice))
        HoverHandler {
          onHoveredChanged: {
            if (hovered) root.showHint(root.t("adaptiveBacklight"), root.t("hintAdaptiveBacklight"), modeAbmDrop)
            else root.hideHint(modeAbmDrop)
          }
        }
      }
    }
  }
}
