import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Services.UPower
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Panel {
  id: root
  moduleName: "io.github.basko23.asus-power"
  ipcTarget: moduleName
  manageIpc: false
  ShellIpc {
    target: root.ipcTarget
    function open(): void { root.open() }
    function close(): void { root.close() }
    function toggle(): void { root.toggle() }
    function overview(): void { root.changePage("main"); root.open() }
    function fans(): void { root.changePage("fans"); root.open() }
    function power(): void { root.changePage("power"); root.open() }
    function keyboard(): void { root.changePage("keyboard"); root.open() }
  }
  implicitWidth: barButton.implicitWidth
  implicitHeight: barButton.implicitHeight

  readonly property string icon: "󰓅"
  readonly property string localTool: Quickshell.env("HOME") + "/.local/bin/asus-power-omarchy"
  readonly property string rootTool: "/usr/local/bin/asus-power-omarchy"
  readonly property bool writable: hardwareState.privileged_helper === true && !actions.running
  property var hardwareState: ({ laptop: {} })
  property var gpu: ({})
  property string tab: "main"
  readonly property bool modePage: tab === "fans" || tab === "power"
  property var catalog: ({})
  property var modeDetail: ({})
  property var factoryCurves: ({})
  property int editId: -1

  function readMode() {
    if (modeRead.running || editId < 0) return
    modeRead.command = [localTool, "mode-get", String(editId)]
    modeRead.running = true
  }
  function changePage(page) {
    tab = page
    if (modePage && editId < 0) {
      editId = catalog.mode ?? -1
      readMode()
    }
  }
  property string output: ""
  property string statusKey: ""
  property string operation: ""
  property var operationArgs: []
  property bool failed: false
  property bool rootAction: false
  property string effect: "static"
  property string auraSpeed: "normal"
  property string auraZone: "1"

  PersistentProperties {
    id: preferences
    reloadableId: "asus.power.preferences"
    property bool automaticRefresh: false
  }

  Connections {
    target: UPower
    function onOnBatteryChanged() {
      if (preferences.automaticRefresh && !actions.running)
        root.call(["refresh", "auto"], false)
    }
  }

  readonly property var hw: hardwareState.laptop ?? ({})
  readonly property string applyLabel: tr.t("apply")
  readonly property string activeModeName: {
    const modes = catalog.modes ?? []
    const found = modes.find(m => m.id === catalog.mode)
    return found ? found.name : ""
  }
  readonly property string activeGpuMode: hardwareState.gpu_state?.target ?? hardwareState.gpu_state?.mode ?? ""

  Translations { id: tr; directory: Qt.resolvedUrl("i18n") }
  function t(key) { return tr.t(key) }
  function plain(text) {
    return String(text ?? "").replace(/[<>&]/g, "")
  }
  function reading(value, digits) {
    return Commons.I18n.formatNumber(Number(value), digits ?? 0)
  }
  function hexColor(text, fallback) {
    const clean = String(text ?? "").trim().replace(/^#/, "")
    return /^[0-9a-fA-F]{6}$/.test(clean) ? ("#" + clean) : fallback
  }
  function show(key, error, details) {
    statusKey = key
    output = String(details || "").trim().slice(0, key === "fanInfo" ? 1400 : 360)
    failed = error
    if (key === "done" && !error) statusClearTimer.restart()
    else statusClearTimer.stop()
  }
  function refresh() {
    if (!statusRead.running) statusRead.running = true
    if (!catalogRead.running) catalogRead.running = true
  }
  function call(args, elevated) {
    if (actions.running) return
    rootAction = elevated === true
    operation = args[0]
    operationArgs = args
    show("working", false, "")
    actions.command = (rootAction ? ["/usr/bin/pkexec", rootTool] : [localTool]).concat(args.map(String))
    actions.running = true
  }
  function assignMode(mode, source) {
    if (!mode || actions.running) return
    const selectedSource = source === "current" && hw.ac != null ? (hw.ac ? "ac" : "battery") : source
    if (writable) {
      call(["mode-select", mode.id, selectedSource, catalog.mode_ac ?? 1, catalog.mode_battery ?? 2], true)
    } else if (mode.builtin) {
      const profile = ["balanced", "performance", "power-saver"][mode.base]
      if (profile) call(["profile", selectedSource === "current" ? "autodetect" : selectedSource, profile], false)
    }
  }
  function gpuModeName(mode) {
    return ({ eco: "Eco", standard: "Standard", optimized: "Optimized", ultimate: "Ultimate", smart: "Smart" })[mode] ?? mode
  }
  function range(value, min, max) {
    return { current: value, min: min, max: max }
  }

  onOpenedChanged: {
    if (opened) {
      gpu = ({})
      statusKey = ""
      output = ""
      refresh()
    }
  }

  Timer {
    id: statusClearTimer
    interval: 3500
    onTriggered: {
      if (root.statusKey === "done" && !root.failed) {
        root.statusKey = ""
        root.output = ""
      }
    }
  }

  Timer {
    running: root.opened && !actions.running
    repeat: true
    interval: 2500
    onTriggered: root.refresh()
  }

  Process {
    id: statusRead
    command: [root.localTool, "status"]
    stdout: StdioCollector {
      onStreamFinished: {
        if (text.length > 20000 || text.trim() === "") return
        try {
          const value = JSON.parse(text)
          if (value.laptop && typeof value.laptop === "object") root.hardwareState = value
        } catch (_) {
          root.show("statusError", true, "")
        }
      }
    }
    onExited: function(code) {
      if (code !== 0) root.show("statusError", true, "")
    }
  }

  Process {
    id: catalogRead
    command: [root.localTool, "mode-list"]
    stdout: StdioCollector {
      onStreamFinished: {
        if (text.length > 20000 || !text.trim()) return
        try {
          const state = JSON.parse(text)
          const previousMode = root.catalog.mode
          root.catalog = state
          if (root.opened && root.modePage && !actions.running
            && (root.editId < 0 || previousMode !== state.mode && root.editId === previousMode
              && popout.loadedContent?.editingMode === false)) {
            root.editId = state.mode
            root.readMode()
          }
        }
        catch (_) { root.show("statusError", true, "") }
      }
    }
  }

  Process {
    id: modeRead
    stdout: StdioCollector {
      onStreamFinished: {
        if (text.length > 20000 || !text.trim()) return
        try {
          const detail = JSON.parse(text)
          if (detail.id === root.editId) root.modeDetail = detail
          else Qt.callLater(root.readMode)
        }
        catch (_) { root.show("statusError", true, "") }
      }
    }
  }

  Process { id: shareMode }

  Process {
    id: actions
    stdout: StdioCollector { id: result }
    stderr: StdioCollector { id: errors }
    onExited: function(code) {
      Qt.callLater(function() {
        if (code !== 0) {
          root.show("error", true, errors.text)
        } else if (root.operation === "gpu") {
          try {
            if (result.text.length > 6000) throw new Error()
            root.gpu = JSON.parse(result.text)
            root.show("", false, "")
          } catch (_) {
            root.show("statusError", true, "")
          }
        } else if (root.operation === "mode-factory" || root.operation === "mode-add") {
          try {
            const response = JSON.parse(result.text.slice(0, 10000))
            if (root.operation === "mode-factory") root.factoryCurves = response
            else {
              root.editId = response.mode
              root.readMode()
              root.refresh()
            }
            root.show("", false, "")
          } catch (_) { root.show("statusError", true, "") }
        } else if (root.operation === "fan-info") {
          root.show("fanInfo", false, result.text)
        } else {
          root.show("done", false, ["gpu-mode", "gpu-engine"].includes(root.operation) ? result.text : "")
          if (root.operation === "mode-remove") root.editId = 0
          if (root.operation === "mode-select" && !shareMode.running) {
            shareMode.command = [root.localTool, "mode-share", String(root.operationArgs[1]), root.operationArgs[2] ?? "current"]
            shareMode.running = true
          }
          if (["mode-update", "mode-remove"].includes(root.operation) && root.modePage)
            root.readMode()
          root.refresh()
        }
        root.rootAction = false
      })
    }
  }

  WidgetButton {
    id: barButton
    anchors.fill: parent
    bar: root.bar
    text: root.icon
    tooltipText: {
      let parts = [root.t("title")]
      if (root.activeModeName !== "") parts.push(root.plain(root.activeModeName))
      if (root.hardwareState.cpu_temp != null) parts.push(root.reading(root.hardwareState.cpu_temp) + " °C")
      if (root.activeGpuMode !== "") parts.push("GPU: " + root.plain(root.gpuModeName(root.activeGpuMode)))
      return parts.join(" · ")
    }
    onPressed: function(button) {
      if (button === Qt.LeftButton) root.toggle()
      else if (button === Qt.RightButton) {
        root.changePage("fans")
        root.open()
      }
    }
  }

  component MetricTile: Rectangle {
    property string label: ""
    property string value: ""
    property bool accentValue: false
    Layout.fillWidth: true
    Layout.preferredWidth: 1
    implicitHeight: tileColumn.implicitHeight + Style.spacing.sm * 2
    radius: Style.radii.sm
    color: Style.selectedFillFor(Commons.Color.popups.text, Commons.Color.accent)
    border.width: 1
    border.color: Style.borderFor(Commons.Color.popups.text)

    ColumnLayout {
      id: tileColumn
      anchors.fill: parent
      anchors.margins: Style.spacing.sm
      spacing: 2

      Text {
        Layout.fillWidth: true
        text: parent.parent.label
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: Commons.Color.popups.text
        opacity: 0.72
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
      }
      Text {
        Layout.fillWidth: true
        text: parent.parent.value
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: parent.parent.accentValue ? Commons.Color.accent : Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.body
        font.bold: true
      }
    }
  }

  KeyboardPanel {
    id: popout
    anchorItem: barButton
    owner: root
    bar: root.bar
    open: root.opened
    yielding: root.rootAction && actions.running
    focusTarget: popout.loadedContent
    contentWidth: popout.fittedContentWidth(Style.space(500))
    contentHeight: popout.fittedContentHeight(popout.loadedContentHeight, Style.space(650))

    content: FocusScope {
      property bool editingMode: editor.dirty
      anchors.fill: parent
      implicitHeight: header.implicitHeight + stack.implicitHeight
        + (feedbackBanner.visible ? feedbackBanner.implicitHeight + frame.spacing : 0)
        + (editorFooter.visible ? editorFooter.implicitHeight + frame.spacing : 0) + frame.spacing
      Keys.priority: Keys.AfterItem
      Keys.onEscapePressed: root.close()

      ColumnLayout {
        id: frame
        anchors.fill: parent
        spacing: Style.spacing.md

        ColumnLayout {
          id: header
          Layout.fillWidth: true
          spacing: Style.spacing.md

          PanelHero {
            Layout.fillWidth: true
            foreground: Commons.Color.popups.text
            title: root.t("title")
            meta: (root.hw.model ?? "").replace(/\b([A-Z0-9]+)_\1$/i, "$1")
            metaOpacity: 0.85
            iconComponent: Component {
              Text {
                text: root.icon
                textFormat: Text.PlainText
                color: Commons.Color.accent
                font.family: Style.font.family
                font.pixelSize: Style.font.display
              }
            }
            trailingControl: Component {
              PanelActionButton {
                iconText: "󰑐"
                tooltipText: root.t("refresh")
                focusable: true
                bordered: true
                onClicked: root.refresh()
              }
            }
          }

          RowLayout {
            Layout.fillWidth: true
            spacing: Style.spacing.xs

            Repeater {
              model: [
                { id: "main", label: root.t("tabOverview") },
                { id: "fans", label: root.t("tabFans") },
                { id: "power", label: root.t("tabPower") },
                { id: "keyboard", label: root.t("tabKeyboard") }
              ]
              delegate: Button {
                required property var modelData
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                text: modelData.label
                selected: root.tab === modelData.id
                focusable: true
                bordered: true
                onClicked: {
                  root.changePage(modelData.id)
                  scroll.contentY = 0
                }
              }
            }
          }

          PanelSeparator { Layout.fillWidth: true }
        }

        Flickable {
          id: scroll
          Layout.fillWidth: true
          Layout.fillHeight: true
          contentWidth: width
          contentHeight: stack.implicitHeight
          clip: true
          boundsBehavior: Flickable.StopAtBounds
          flickableDirection: Flickable.VerticalFlick

          WheelScroll { flickable: scroll }

          Column {
            id: stack
            width: scroll.width
            spacing: Style.spacing.md

            // ===================== OVERVIEW TAB =====================
            Column {
              width: parent.width
              visible: root.tab === "main"
              spacing: Style.spacing.md

              RowLayout {
                width: parent.width
                spacing: Style.spacing.sm

                MetricTile {
                  label: root.hw.ac === false ? root.t("battery") : root.t("ac")
                  value: root.hw.battery != null ? root.reading(root.hw.battery) + "%" : (root.hw.ac === false ? root.t("battery") : root.t("ac"))
                  accentValue: root.hw.ac === true
                }
                MetricTile {
                  visible: root.hardwareState.cpu_temp != null
                  label: "CPU"
                  value: root.reading(root.hardwareState.cpu_temp) + " °C"
                  accentValue: (root.hardwareState.cpu_temp ?? 0) >= 80
                }
                MetricTile {
                  visible: root.hw.fan_rpms?.cpu != null
                  label: root.t("cpuFanLabel")
                  value: root.reading(root.hw.fan_rpms?.cpu ?? 0) + " RPM"
                }
                MetricTile {
                  visible: root.hw.fan_rpms?.gpu != null
                  label: root.t("gpuFanLabel")
                  value: root.reading(root.hw.fan_rpms?.gpu ?? 0) + " RPM"
                }
              }

              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("performanceMode")
              }
              Flow {
                width: parent.width
                spacing: Style.spacing.sm
                Repeater {
                  model: root.catalog.modes ?? []
                  delegate: Button {
                    required property var modelData
                    text: modelData.name
                    selected: modelData.id === root.catalog.mode
                    bordered: true
                    focusable: true
                    enabled: root.writable || modelData.builtin
                    onClicked: root.assignMode(modelData, "current")
                  }
                }
              }

              PanelSeparator { width: parent.width }

              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("gpuMode")
              }
              Flow {
                width: parent.width
                spacing: Style.spacing.sm
                Repeater {
                  model: root.hardwareState.gpu_state?.choices ?? []
                  delegate: Button {
                    required property var modelData
                    text: root.gpuModeName(modelData.mode)
                    selected: root.activeGpuMode === modelData.mode
                    enabled: modelData.available && (root.writable
                      || root.hw.gpu_backend === "supergfxd" && ["eco", "standard"].includes(modelData.mode))
                    focusable: true
                    bordered: true
                    opacity: enabled ? 1 : 0.55
                    onClicked: {
                      if (root.writable) root.call(["gpu-mode", modelData.mode], true)
                      else root.call(["gpu-mode", modelData.mode === "eco" ? "integrated" : "hybrid"], false)
                    }
                  }
                }
              }
              Text {
                width: parent.width
                text: (root.hardwareState.gpu_state?.choices ?? []).filter(choice => choice.reason)
                  .map(choice => root.gpuModeName(choice.mode) + " · " + choice.reason)
                  .concat(!root.hardwareState.privileged_helper && root.hardwareState.gpu_state?.modes?.includes("optimized")
                    ? [root.t("optimizedHelperHint")] : []).join("\n")
                visible: text !== ""
                textFormat: Text.PlainText
                color: Commons.Color.popups.text
                opacity: 0.72
                font.family: Style.font.family
                font.pixelSize: Style.font.bodySmall
                wrapMode: Text.Wrap
              }

              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("gpuEngine")
              }
              ButtonGroup {
                value: root.hardwareState.gpu_state?.engine ?? ""
                options: [{ value: "firmware", label: "Firmware" }]
                  .concat(root.hardwareState.gpu_state?.cardwire_installed ? [{ value: "cardwire", label: "Cardwire" }] : [])
                  .concat(root.hardwareState.gpu_state?.supergfx_installed ? [{ value: "supergfx", label: "Supergfx" }] : [])
                enabled: root.writable
                onChanged: value => root.call(["gpu-engine", value], true)
              }

              PanelSeparator { width: parent.width }

              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("display")
              }
              ButtonGroup {
                options: [
                  { value: "low", label: root.t("lowHz") },
                  { value: "high", label: root.t("highHz") },
                  { value: "auto", label: root.t("sourceHz") }
                ]
                value: preferences.automaticRefresh ? "auto" : ""
                onChanged: function(value) {
                  preferences.automaticRefresh = value === "auto"
                  root.call(["refresh", value], false)
                }
              }
              Button {
                visible: root.hw.overdrive != null
                text: root.t(root.hw.overdrive === 1 ? "overdriveOff" : "overdriveOn")
                focusable: true
                bordered: true
                selected: root.hw.overdrive === 1
                enabled: root.writable
                onClicked: root.call(["overdrive", root.hw.overdrive === 1 ? 0 : 1], true)
              }

              PanelSeparator { width: parent.width; visible: root.hw.aura === true }
              PanelSectionHeader {
                width: parent.width
                visible: root.hw.aura === true
                foreground: Commons.Color.popups.text
                text: root.t("keyboardBrightness")
              }
              ButtonGroup {
                visible: root.hw.aura === true
                value: ["off", "low", "med", "high"][root.hw.keyboard ?? -1] ?? ""
                options: ["off", "low", "med", "high"].map(value => ({ value, label: root.t(value) }))
                onChanged: value => root.call(["keyboard", value], false)
              }

              PanelSeparator { width: parent.width; visible: root.hw.charge_limit != null }
              PanelSectionHeader {
                width: parent.width
                visible: root.hw.battery != null && root.hw.charge_limit != null
                foreground: Commons.Color.popups.text
                text: root.t("batteryStatus").arg(root.reading(root.hw.battery ?? 0))
              }
              LimitRow {
                width: parent.width
                label: root.t("charge")
                unit: "%"
                currentPrefix: root.t("currentValue")
                applyLabel: root.applyLabel
                limits: root.hw.charge_limit != null ? root.range(root.hw.charge_limit, 40, 100) : null
                writable: root.hw.asusctl === true && !actions.running
                onApply: value => root.call(["charge", value], false)
              }
              Button {
                visible: root.hw.charge_limit != null && root.hw.asusctl === true
                text: root.t("chargeOnce")
                bordered: true
                focusable: true
                onClicked: root.call(["charge-once"], false)
              }
            }

            // ===================== KEYBOARD TAB =====================
            Column {
              width: parent.width
              visible: root.tab === "keyboard"
              spacing: Style.spacing.md

              PanelSectionHeader {
                width: parent.width
                visible: root.hw.aura === true
                foreground: Commons.Color.popups.text
                text: root.t("keyboardBrightness")
              }
              ButtonGroup {
                visible: root.hw.aura === true
                value: ["off", "low", "med", "high"][root.hw.keyboard ?? -1] ?? ""
                options: ["off", "low", "med", "high"].map(value => ({ value, label: root.t(value) }))
                onChanged: value => root.call(["keyboard", value], false)
              }

              Column {
                id: auraEffect
                visible: (root.hw.aura_modes?.length ?? 0) > 0
                width: parent.width
                spacing: Style.spacing.sm

                PanelSeparator { width: parent.width }
                PanelSectionHeader {
                  width: parent.width
                  foreground: Commons.Color.popups.text
                  text: root.t("lightingEffect")
                }
                InlineChoices {
                  width: parent.width
                  value: root.effect
                  options: (root.hw.aura_modes ?? []).concat(
                    (root.hw.aura_modes ?? []).includes("static") ? ["temperature", "battery", "power", "gpu"] : []
                  ).map(effect => ({ value: effect, label: root.t(effect) }))
                  onChosen: value => root.effect = value
                }
              }

              ButtonGroup {
                visible: auraEffect.visible && !["static", "pulse", "comet", "flash", "temperature", "battery", "power", "gpu"].includes(root.effect)
                value: root.auraSpeed
                options: [
                  { value: "slow", label: root.t("speedSlow") },
                  { value: "normal", label: root.t("speedNormal") },
                  { value: "fast", label: root.t("speedFast") }
                ]
                onChanged: value => root.auraSpeed = value
              }

              Flow {
                width: parent.width
                visible: auraEffect.visible
                spacing: Style.spacing.sm

                Row {
                  spacing: Style.spacing.xs
                  visible: !["rainbow-cycle", "rainbow-wave", "rain", "temperature", "battery", "power", "gpu"].includes(root.effect)
                  Rectangle {
                    width: Style.space(28)
                    height: Style.space(28)
                    anchors.verticalCenter: parent.verticalCenter
                    radius: Style.radii.sm
                    color: root.hexColor(colorOne.text, "#44BAFF")
                    border.width: 1
                    border.color: Style.borderFor(Commons.Color.popups.text)
                  }
                  TextField {
                    id: colorOne
                    width: Style.space(92)
                    placeholderText: "44BAFF"
                  }
                }
                Row {
                  spacing: Style.spacing.xs
                  visible: ["breathe", "stars"].includes(root.effect)
                  Rectangle {
                    width: Style.space(28)
                    height: Style.space(28)
                    anchors.verticalCenter: parent.verticalCenter
                    radius: Style.radii.sm
                    color: root.hexColor(colorTwo.text, "#FFD044")
                    border.width: 1
                    border.color: Style.borderFor(Commons.Color.popups.text)
                  }
                  TextField {
                    id: colorTwo
                    width: Style.space(92)
                    placeholderText: "FFD044"
                  }
                }
                Button {
                  text: root.applyLabel
                  focusable: true
                  bordered: true
                  enabled: !actions.running && (!["temperature", "battery", "power", "gpu"].includes(root.effect) || root.writable)
                  onClicked: {
                    if (["temperature", "battery", "power", "gpu"].includes(root.effect)) {
                      root.call(["aura-auto", root.effect], true)
                    } else {
                      let args = ["aura-effect", root.effect, root.auraSpeed, colorOne.text || "44BAFF"]
                      if (colorTwo.visible) args.push(colorTwo.text || "FFD044")
                      root.call(args, false)
                    }
                  }
                }
                Button {
                  visible: root.hardwareState.privileged_helper === true
                  text: root.t("auraManual")
                  bordered: true
                  focusable: true
                  onClicked: root.call(["aura-auto", "off"], true)
                }
              }

              Column {
                visible: (root.hw.aura_zones?.length ?? 0) > 0
                width: parent.width
                spacing: Style.spacing.sm
                PanelSeparator { width: parent.width }
                PanelSectionHeader {
                  width: parent.width
                  foreground: Commons.Color.popups.text
                  text: root.t("auraZones")
                }
                ButtonGroup {
                  value: root.auraZone
                  options: (root.hw.aura_zones ?? []).map(zone => ({
                    value: String(zone), label: root.reading(zone)
                  }))
                  onChanged: value => root.auraZone = value
                }
                Row {
                  spacing: Style.spacing.sm
                  Rectangle {
                    width: Style.space(28)
                    height: Style.space(28)
                    anchors.verticalCenter: parent.verticalCenter
                    radius: Style.radii.sm
                    color: root.hexColor(zoneColor.text, "#44BAFF")
                    border.width: 1
                    border.color: Style.borderFor(Commons.Color.popups.text)
                  }
                  TextField {
                    id: zoneColor
                    width: Style.space(102)
                    placeholderText: "44BAFF"
                  }
                  Button {
                    text: root.applyLabel
                    focusable: true
                    bordered: true
                    enabled: !actions.running && zoneColor.text !== ""
                    onClicked: root.call(["aura-zone", root.auraZone, zoneColor.text], false)
                  }
                }
              }

              Column {
                visible: root.hardwareState.privileged_helper === true && auraEffect.visible
                width: parent.width
                spacing: Style.spacing.sm
                PanelSeparator { width: parent.width }
                PanelSectionHeader {
                  width: parent.width
                  foreground: Commons.Color.popups.text
                  text: root.t("auraProfiles")
                }
                RowLayout {
                  width: parent.width
                  spacing: Style.spacing.sm
                  TextField {
                    id: auraProfileName
                    Layout.fillWidth: true
                    placeholderText: root.t("auraProfileName")
                    maximumLength: 40
                    enabled: root.writable
                  }
                  Button {
                    text: root.t("saveAuraProfile")
                    bordered: true
                    focusable: true
                    enabled: root.writable && auraProfileName.text.trim() !== ""
                    onClicked: {
                      let args = ["aura-profile-save", auraProfileName.text.trim(), root.effect, root.auraSpeed, colorOne.text || "44BAFF"]
                      if (colorTwo.visible) args.push(colorTwo.text || "FFD044")
                      root.call(args, true)
                      auraProfileName.clear()
                    }
                  }
                }
                Repeater {
                  model: root.hardwareState.aura_profiles ?? []
                  delegate: RowLayout {
                    required property var modelData
                    width: parent.width
                    spacing: Style.spacing.sm
                    Button {
                      text: modelData.name + (modelData.game ? " (" + modelData.game + ")" : "")
                      selected: root.hardwareState.active_aura_profile === modelData.name
                      bordered: true
                      focusable: true
                      enabled: root.writable
                      onClicked: root.call(["aura-profile-apply", modelData.name], true)
                    }
                    TextField {
                      Layout.fillWidth: true
                      text: modelData.game ?? ""
                      placeholderText: root.t("gameProcess")
                      maximumLength: 40
                      enabled: root.writable
                      onAccepted: root.call(["aura-game-bind", modelData.name, text.trim() || "off"], true)
                    }
                    Button {
                      text: root.t("delete")
                      bordered: true
                      focusable: true
                      enabled: root.writable
                      onClicked: root.call(["aura-profile-delete", modelData.name], true)
                    }
                  }
                }
              }

              Column {
                visible: root.hardwareState.privileged_helper === true
                width: parent.width
                spacing: Style.spacing.sm
                PanelSeparator { width: parent.width }
                PanelSectionHeader {
                  width: parent.width
                  foreground: Commons.Color.popups.text
                  text: root.t("rogKey")
                }
                InlineChoices {
                  width: parent.width
                  enabled: root.writable
                  value: root.hardwareState.keys?.rog_key ?? "open"
                  options: [
                    { value: "open", label: root.t("keyOpen") },
                    { value: "next", label: root.t("keyNext") },
                    { value: "none", label: root.t("keyNone") }
                  ]
                  onChosen: value => root.call(["rog-key", value], true)
                }
                PanelSectionHeader {
                  width: parent.width
                  foreground: Commons.Color.popups.text
                  text: root.t("fanKey")
                }
                InlineChoices {
                  width: parent.width
                  enabled: root.writable
                  value: root.hardwareState.keys?.fan_key ?? "none"
                  options: [
                    { value: "next", label: root.t("keyNext") },
                    { value: "none", label: root.t("keyNone") }
                  ]
                  onChosen: value => root.call(["fan-key", value], true)
                }
              }
            }

            // ===================== POWER AUTO MODES =====================
            Column {
              width: parent.width
              visible: root.tab === "power"
              spacing: Style.spacing.md

              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("autoPowerModes")
              }

              Repeater {
                model: [
                  { id: "ac", title: root.t("pluggedIn"), active: root.hw.ac === true, mode: root.catalog.mode_ac },
                  { id: "battery", title: root.t("onBattery"), active: root.hw.ac === false, mode: root.catalog.mode_battery }
                ]
                delegate: Column {
                  required property var modelData
                  width: parent.width
                  spacing: Style.spacing.sm

                  RowLayout {
                    width: parent.width
                    Text {
                      Layout.fillWidth: true
                      text: modelData.title
                      textFormat: Text.PlainText
                      color: Commons.Color.popups.text
                      font.family: Style.font.family
                      font.pixelSize: Style.font.body
                      font.bold: true
                    }
                    Text {
                      visible: modelData.active
                      text: root.t("inUse")
                      textFormat: Text.PlainText
                      color: Commons.Color.accent
                      font.family: Style.font.family
                      font.pixelSize: Style.font.bodySmall
                      font.bold: true
                    }
                  }
                  InlineChoices {
                    width: parent.width
                    value: String(modelData.mode ?? "")
                    options: (root.catalog.modes ?? []).map(mode => ({
                      value: mode.id, label: mode.name, enabled: !actions.running && (mode.builtin || root.writable)
                    }))
                    onChosen: value => root.assignMode(root.catalog.modes.find(mode => mode.id === Number(value)), modelData.id)
                  }
                }
              }

              PanelSeparator { width: parent.width }
            }

            // ===================== SHARED MODE EDITOR (FANS / POWER) =====================
            ModeEditor {
              id: editor
              width: parent.width
              visible: root.modePage
              catalog: root.catalog
              detail: root.modeDetail
              hardware: root.hardwareState
              strings: tr
              selectedMode: root.editId
              section: root.tab
              busy: actions.running
              writable: root.writable
              onSelectMode: id => {
                if (root.editId === id) return
                root.editId = id
                root.readMode()
              }
              onCommand: (args, privileged) => root.call(args, privileged)
              Connections {
                target: root
                function onFactoryCurvesChanged() {
                  for (const fan of root.hw.fans ?? []) {
                    if (root.factoryCurves[fan]) editor.stageCurve(fan, root.factoryCurves[fan])
                  }
                }
              }
            }

            // ===================== SYSTEM CPU FREQ & BATTERY (POWER TAB) =====================
            Column {
              width: parent.width
              visible: root.tab === "power"
              spacing: Style.spacing.md

              PanelSeparator { width: parent.width }
              PanelSectionHeader {
                width: parent.width
                foreground: Commons.Color.popups.text
                text: root.t("systemCpuFreq")
              }
              LimitRow {
                width: parent.width
                label: root.t("frequency")
                unit: "MHz"
                currentPrefix: root.t("currentValue")
                keyboardStep: 25
                applyLabel: root.applyLabel
                limits: root.hardwareState.frequency ? root.range(Math.floor(root.hardwareState.frequency.current / 1000),
                  Math.ceil(root.hardwareState.frequency.min / 1000), Math.floor(root.hardwareState.frequency.max / 1000)) : null
                writable: !actions.running && (!root.hardwareState.frequency_requires_root || root.writable)
                onApply: value => root.call(["frequency", value], root.hardwareState.frequency_requires_root === true)
              }

              PanelSeparator { width: parent.width; visible: root.hardwareState.gpu_available === true || root.hw.dynamic_boost != null || root.hw.gpu_temp_target != null }

              PanelSectionHeader {
                width: parent.width
                visible: root.hardwareState.gpu_available === true || root.hw.dynamic_boost != null || root.hw.gpu_temp_target != null
                foreground: Commons.Color.popups.text
                text: root.t("graphicsReadings")
              }
              Button {
                visible: root.hardwareState.gpu_available === true
                text: root.t("readGpu")
                focusable: true
                bordered: true
                enabled: !actions.running
                onClicked: root.call(["gpu"], false)
              }
              Rectangle {
                width: parent.width
                visible: root.gpu.name !== undefined
                implicitHeight: gpuReadout.implicitHeight + Style.spacing.md * 2
                radius: Style.radii.sm
                color: Style.selectedFillFor(Commons.Color.popups.text, Commons.Color.accent)
                border.width: 1
                border.color: Style.borderFor(Commons.Color.popups.text)

                Text {
                  id: gpuReadout
                  anchors.fill: parent
                  anchors.margins: Style.spacing.md
                  textFormat: Text.PlainText
                  text: (root.gpu.name ?? "") + "\n" + root.t("gpuReadings")
                    .arg(root.gpu.power == null ? "—" : root.reading(root.gpu.power, 1))
                    .arg(root.gpu.temperature == null ? "—" : root.reading(root.gpu.temperature))
                    .arg(root.gpu.clock == null ? "—" : root.reading(root.gpu.clock))
                  wrapMode: Text.Wrap
                  color: Commons.Color.popups.text
                  font.family: Style.font.family
                  font.pixelSize: Style.font.body
                }
              }
              LimitRow {
                width: parent.width
                label: root.t("gpu-power")
                unit: "W"
                currentPrefix: root.t("currentValue")
                applyLabel: root.applyLabel
                limits: root.gpu.power_range
                writable: root.writable
                onApply: value => root.call(["gpu-power", value], true)
              }
              LimitRow {
                width: parent.width
                label: root.t("gpu-clock")
                unit: "MHz"
                currentPrefix: root.t("currentValue")
                keyboardStep: 15
                allowUnchanged: true
                applyLabel: root.applyLabel
                limits: root.gpu.clock_range
                writable: root.writable
                onApply: value => root.call(["gpu-clock", 210, value], true)
              }
              Flow {
                width: parent.width
                visible: root.gpu.name !== undefined
                spacing: Style.spacing.sm
                Button {
                  text: root.t("resetPower")
                  bordered: true
                  focusable: true
                  enabled: root.writable && root.gpu.default_limit != null
                  onClicked: root.call(["gpu-power-reset"], true)
                }
                Button {
                  text: root.t("resetClock")
                  bordered: true
                  focusable: true
                  enabled: root.writable
                  onClicked: root.call(["gpu-clock-reset"], true)
                }
              }
              LimitRow {
                width: parent.width
                label: root.t("dynamic-boost")
                unit: "W"
                currentPrefix: root.t("currentValue")
                applyLabel: root.applyLabel
                limits: root.hw.dynamic_boost
                writable: root.writable
                onApply: value => root.call(["dynamic-boost", value], true)
              }
              LimitRow {
                width: parent.width
                label: root.t("gpu-temperature")
                unit: "°C"
                currentPrefix: root.t("currentValue")
                applyLabel: root.applyLabel
                limits: root.hw.gpu_temp_target
                writable: root.writable
                onApply: value => root.call(["gpu-temperature", value], true)
              }
            }
          }
        }

        RowLayout {
          id: editorFooter
          visible: root.modePage
          Layout.fillWidth: true
          spacing: Style.spacing.sm

          Text {
            visible: root.modePage && editor.dirty
            Layout.fillWidth: true
            text: root.t("unsavedChanges")
            textFormat: Text.PlainText
            color: Commons.Color.accent
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
            font.bold: true
          }

          Item { visible: root.modePage && !editor.dirty; Layout.fillWidth: true; height: 1 }

          Button {
            visible: root.modePage && editor.dirty
            text: root.t("discard")
            bordered: true
            focusable: true
            enabled: editor.editable
            onClicked: editor.discard()
          }

          Button {
            visible: root.modePage
            text: root.applyLabel
            Layout.minimumWidth: Style.space(96)
            bordered: true
            selected: editor.dirty
            enabled: editor.editable && editor.dirty
            focusable: true
            onClicked: editor.submit()
          }
        }

        Rectangle {
          id: feedbackBanner
          Layout.fillWidth: true
          visible: (root.statusKey !== "" && root.statusKey !== "fanInfo")
            || root.hardwareState.privileged_helper === false
          implicitHeight: feedback.implicitHeight + Style.spacing.sm * 2
          radius: Style.radii.sm
          color: Style.selectedFillFor(Commons.Color.popups.text,
            root.failed ? Commons.Color.urgent : Commons.Color.accent)
          border.width: 1
          border.color: root.failed ? Commons.Color.urgent : Style.borderFor(Commons.Color.popups.text)

          Text {
            id: feedback
            anchors.fill: parent
            anchors.margins: Style.spacing.sm
            textFormat: Text.PlainText
            text: root.statusKey !== "" && root.statusKey !== "fanInfo"
              ? root.t(root.statusKey) + (root.output !== "" ? "\n" + root.output : "")
              : root.t("helper")
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            color: root.failed ? Commons.Color.urgent : Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
          }
        }
      }
    }
  }
}
