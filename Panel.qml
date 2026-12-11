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
  property int purgeDuration: 20
  property int purgeRemaining: 0
  property var updateInfo: null

  PersistentProperties {
    id: preferences
    reloadableId: "asus.power.preferences"
    property bool automaticRefresh: false
    property bool iconOnlyModes: false
    property bool hideHelperBanner: false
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
  function modeIcon(m) {
    if (m?.icon) return m.icon
    return ["󰾅", "", "󰌪"][m?.base ?? 0] ?? root.icon
  }
  function modeHint(m) {
    if (!m) return root.t("hintPerformanceMode")
    if (m.id === 3) return root.t("hintModeExtraSilent")
    if (m.id === 2) return root.t("hintModeSilent")
    if (m.id === 0) return root.t("hintModeBalanced")
    if (m.id === 1) return root.t("hintModeTurbo")
    const baseName = ["Balanced", "Turbo", "Silent"][m.base ?? 0] ?? "Balanced"
    return root.t("hintModeCustom").arg(baseName)
  }
  readonly property string activeModeIcon: {
    const modes = catalog.modes ?? []
    const found = modes.find(m => m.id === catalog.mode)
    return found ? modeIcon(found) : root.icon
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
    if ((key === "done" || key === "igpuRelogin" || key === "upToDate" || key === "copied") && !error) {
      statusClearTimer.interval = key === "igpuRelogin" ? 9000 : 3500
      statusClearTimer.restart()
    } else {
      statusClearTimer.stop()
    }
  }
  function batteryHintBody() {
    const lines = []
    const pb = root.hardwareState.power_breakdown ?? {}
    const total = root.hardwareState.total_power_w
    if (total != null) {
      lines.push("• " + root.t("powerTotal") + ": " + root.reading(total, 1) + " W")
    }
    if (pb.apu_w != null) {
      lines.push("• " + root.t("powerApu") + ": " + root.reading(pb.apu_w, 1) + " W")
    }
    const rt = root.hardwareState.gpu_state?.runtime
    if (rt === "active" && pb.dgpu_w != null) {
      lines.push("• " + root.t("powerDgpu") + ": " + root.reading(pb.dgpu_w, 1) + " W")
    } else {
      const stateTag = rt === "suspended" ? "D3" : (rt === "active" ? "D3…" : "Eco")
      lines.push("• " + root.t("powerDgpu") + ": 0 W (" + stateTag + ")")
    }
    if (pb.other_w != null) {
      lines.push("• " + root.t("powerOther") + ": ~" + root.reading(pb.other_w, 1) + " W")
    }
    if (pb.screen_brightness_pct != null) {
      const abm = root.hw.adaptive_backlight
      const abmPart = abm != null ? (" · ABM " + (abm === 0 ? root.t("off") : String(abm))) : ""
      lines.push("• " + root.t("powerDisplay") + ": " + root.reading(pb.screen_brightness_pct) + "%" + abmPart)
    }
    if (root.hw.keyboard != null) {
      const kbdText = root.hw.keyboard === 0 ? root.t("off") : (root.reading(root.hw.keyboard) + "/3")
      lines.push("• " + root.t("powerKbd") + ": " + kbdText)
    }
    const usb = pb.active_usb ?? []
    if (usb.length > 0) {
      lines.push("• " + root.t("powerUsb") + ": " + usb.join(", "))
    }
    return lines.join("\n")
  }

  function refreshTelemetry() {
    if (!statusRead.running) statusRead.running = true
  }
  function refresh() {
    if (!statusRead.running) statusRead.running = true
    if (!catalogRead.running) catalogRead.running = true
  }
  function call(args, elevated) {
    if (actions.running) return
    if (elevated === true && hardwareState.helper_outdated === true) {
      show("helperUpdateRequired", true, "")
      return
    }
    rootAction = elevated === true
    operation = args[0]
    operationArgs = args
    if (operation === "fan-purge") purgeRemaining = Number(args[1] ?? purgeDuration)
    show("working", false, "")
    const tool = rootAction ? rootTool : localTool
    actions.command = (rootAction ? ["/usr/bin/pkexec", tool] : [tool]).concat(args.map(String))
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
  function gpuModeHint(mode) {
    const map = {
      eco: "hintGpuEco",
      standard: "hintGpuStandard",
      optimized: "hintGpuOptimized",
      smart: "hintGpuSmart",
      ultimate: "hintGpuUltimate"
    }
    return map[mode] ? root.t(map[mode]) : ""
  }
  function range(value, min, max) {
    return { current: value, min: min, max: max }
  }

  property string hintTitle: ""
  property string hintBody: ""
  property var hintOwner: null
  property int hintX: 0
  property int hintY: 0

  function setHint(title, body, owner) {
    hintOwner = owner
    hintTitle = String(title ?? "")
    hintBody = String(body ?? "")
    if (owner && popout.loadedContent && typeof owner.mapToItem === "function") {
      const cardPt = popout.loadedContent.mapToItem(null, 0, 0)
      const itemPt = owner.mapToItem(null, 0, 0)
      hintX = Math.max(Style.space(8), Math.round(cardPt.x) - Style.spacing.popupPadding - Style.space(10))
      hintY = Math.max(Style.space(8), Math.round(itemPt.y))
    }
  }
  function clearHint(owner) {
    if (hintOwner === owner) {
      hintOwner = null
      hintTitle = ""
      hintBody = ""
    }
  }

  Component.onCompleted: refresh()

  onOpenedChanged: {
    if (opened) {
      gpu = ({})
      statusKey = ""
      output = ""
      hintOwner = null
      hintTitle = ""
      hintBody = ""
      refresh()
    }
  }

  Timer {
    id: statusClearTimer
    interval: 3500
    onTriggered: {
      if ((root.statusKey === "done" || root.statusKey === "igpuRelogin" || root.statusKey === "upToDate" || root.statusKey === "copied") && !root.failed) {
        root.statusKey = ""
        root.output = ""
      }
    }
  }

  Timer {
    id: purgeTimer
    interval: 1000
    repeat: true
    running: root.purgeRemaining > 0
    onTriggered: root.purgeRemaining = Math.max(0, root.purgeRemaining - 1)
  }

  Timer {
    running: root.opened && !actions.running
    repeat: true
    interval: 3000
    onTriggered: root.refreshTelemetry()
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

  readonly property string helperUpdateCmd: {
    const dir = String(root.hardwareState.source_dir ?? "")
    if (!dir || !dir.startsWith("/") || /['\\\x00-\x1f\x7f]/.test(dir)) return ""
    return "cd '" + dir + "' && ./install.sh system"
  }

  Process { id: shareMode }
  Process { id: refreshModeProc }
  Process {
    id: copyCmdProc
    command: ["/usr/bin/wl-copy", root.helperUpdateCmd]
    onExited: function(code) {
      if (code === 0) root.show("copied", false, root.helperUpdateCmd)
    }
  }

  Process {
    id: actions
    stdout: StdioCollector { id: result }
    stderr: StdioCollector { id: errors }
    onExited: function(code) {
      Qt.callLater(function() {
        if (root.operation === "fan-purge") root.purgeRemaining = 0
        if (code !== 0) {
          root.show("error", true, errors.text)
        } else if (root.operation === "check-update") {
          try {
            const info = JSON.parse(result.text.slice(0, 2000))
            root.updateInfo = info
            if (info.update_available === true) root.show("", false, "")
            else root.show("upToDate", false, "v" + (info.current ?? ""))
          } catch (_) {
            root.show("statusError", true, "")
          }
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
        } else if (root.operation === "igpu-only") {
          root.show("igpuRelogin", false, "")
          root.refresh()
        } else {
          root.show("done", false, ["gpu-select", "gpu-mode", "gpu-engine"].includes(root.operation) ? result.text : "")
          if (root.operation === "mode-remove") root.editId = 0
          if (root.operation === "mode-select" && !shareMode.running) {
            shareMode.command = [root.localTool, "mode-share", String(root.operationArgs[1]), root.operationArgs[2] ?? "current"]
            shareMode.running = true
            const chosen = (root.catalog.modes ?? []).find(m => m.id === Number(root.operationArgs[1]))
            if (chosen?.display_refresh) {
              preferences.automaticRefresh = chosen.display_refresh === "auto"
              refreshModeProc.command = [root.localTool, "refresh", chosen.display_refresh]
              refreshModeProc.running = true
            }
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
    text: root.activeModeIcon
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
    id: tileRoot
    property string label: ""
    property string badge: ""
    property string value: ""
    property string subtext: ""
    property color tone: Commons.Color.accent
    property bool accentValue: false
    Layout.fillWidth: true
    Layout.preferredWidth: 1
    implicitHeight: tileColumn.implicitHeight + Style.spacing.sm * 2
    radius: Style.cornerRadius
    color: Qt.rgba(tone.r, tone.g, tone.b, 0.08)
    border.width: 1
    border.color: Qt.rgba(tone.r, tone.g, tone.b, 0.28)

    Rectangle {
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.top: parent.top
      height: Style.space(2)
      radius: Style.cornerRadius
      color: tileRoot.tone
      opacity: 0.75
    }

    ColumnLayout {
      id: tileColumn
      anchors.fill: parent
      anchors.margins: Style.spacing.sm
      spacing: 2

      RowLayout {
        Layout.fillWidth: true
        spacing: Style.spacing.xs

        Text {
          Layout.fillWidth: true
          text: tileRoot.label
          textFormat: Text.PlainText
          elide: Text.ElideRight
          color: Commons.Color.popups.text
          opacity: 0.78
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.bold: true
        }
        Text {
          visible: tileRoot.badge !== ""
          text: tileRoot.badge
          textFormat: Text.PlainText
          color: tileRoot.tone
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
          font.bold: true
        }
      }
      Text {
        Layout.fillWidth: true
        text: tileRoot.value
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: tileRoot.accentValue ? tileRoot.tone : Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.subtitle
        font.bold: true
      }
      Text {
        Layout.fillWidth: true
        visible: tileRoot.subtext !== ""
        text: tileRoot.subtext
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: Commons.Color.popups.text
        opacity: 0.68
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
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
    contentWidth: popout.fittedContentWidth(Style.space(485))
    contentHeight: popout.fittedContentHeight(popout.loadedContentHeight, Style.space(690))

    content: FocusScope {
      property bool editingMode: editor.dirty
      function setHint(title, body, owner) { root.setHint(title, body, owner) }
      function clearHint(owner) { root.clearHint(owner) }
      anchors.fill: parent
      implicitHeight: header.implicitHeight + stack.implicitHeight
        + (feedbackBanner.visible ? feedbackBanner.implicitHeight + frame.spacing : 0)
        + (editorFooter.visible ? editorFooter.implicitHeight + frame.spacing : 0) + frame.spacing
      Keys.priority: Keys.AfterItem
      Keys.onEscapePressed: root.close()

      ColumnLayout {
        id: frame
        anchors.fill: parent
        spacing: Style.spacing.sm

        ColumnLayout {
          id: header
          Layout.fillWidth: true
          spacing: Style.spacing.sm

          PanelHero {
            Layout.fillWidth: true
            foreground: Commons.Color.popups.text
            title: root.t("title")
            meta: (root.hw.model ?? "").replace(/\b([A-Z0-9]+)_\1$/i, "$1")
            metaOpacity: 0.8
            iconComponent: Component {
              LaptopHero {
                gpuActive: root.hardwareState.gpu_state?.runtime === "active"
                onAc: root.hw.ac !== false
              }
            }
            trailingControl: Component {
              Row {
                spacing: Style.spacing.xs
                PanelActionButton {
                  id: helperHeaderBtn
                  visible: preferences.hideHelperBanner && (
                    root.hardwareState.privileged_helper === false
                    || root.hardwareState.polkit_configured === false
                    || root.hardwareState.helper_outdated === true
                  )
                  iconText: "󰒃"
                  tooltipText: root.t("helperUpdateTitle")
                  focusable: true
                  bordered: true
                  enabled: !copyCmdProc.running && !actions.running && (
                    (root.hardwareState.privileged_helper === false || root.hardwareState.helper_outdated === true)
                      ? root.helperUpdateCmd !== ""
                      : true
                  )
                  onClicked: {
                    if (root.hardwareState.privileged_helper === false || root.hardwareState.helper_outdated === true) {
                      if (root.helperUpdateCmd !== "") copyCmdProc.running = true
                    } else {
                      root.call(["polkit-install"], true)
                    }
                  }
                  HoverHandler {
                    onHoveredChanged: {
                      if (hovered) root.setHint(
                        root.t("helperUpdateTitle"),
                        root.t("helperUpdateRequired") + "\n\n" + root.t("hintHelperHeaderBtn"),
                        helperHeaderBtn
                      )
                      else root.clearHint(helperHeaderBtn)
                    }
                  }
                }
                PanelActionButton {
                  id: checkUpdateBtn
                  iconText: "󰚰"
                  tooltipText: root.t("checkUpdates")
                  focusable: true
                  bordered: true
                  enabled: !actions.running
                  onClicked: root.call(["check-update"], false)
                  HoverHandler {
                    onHoveredChanged: {
                      if (hovered) root.setHint(root.t("checkUpdates"), root.t("hintCheckUpdates"), checkUpdateBtn)
                      else root.clearHint(checkUpdateBtn)
                    }
                  }
                }
                PanelActionButton {
                  iconText: "󰑐"
                  tooltipText: root.t("refresh")
                  focusable: true
                  bordered: true
                  onClicked: root.refresh()
                }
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
                implicitHeight: Style.space(30)
                fontSize: Style.font.bodySmall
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
        }

        Flickable {
          id: scroll
          Layout.fillWidth: true
          Layout.fillHeight: true
          contentWidth: width
          contentHeight: stack.implicitHeight
          clip: true
          interactive: !editor.draggingCurve
          boundsBehavior: Flickable.StopAtBounds
          flickableDirection: Flickable.VerticalFlick

          WheelScroll { flickable: scroll }

          Column {
            id: stack
            width: scroll.width
            spacing: Style.spacing.lg

            SectionCard {
              width: parent.width
              visible: !preferences.hideHelperBanner && (
                root.hardwareState.privileged_helper === false
                || root.hardwareState.polkit_configured === false
                || root.hardwareState.helper_outdated === true
              )
              icon: "󰒃"
              title: root.hardwareState.helper_outdated === true || root.hardwareState.privileged_helper === false
                ? root.t("helperUpdateTitle")
                : root.t("polkitTitle")
              hint: root.hardwareState.helper_outdated === true || root.hardwareState.privileged_helper === false
                ? root.t("hintHelperUpdate")
                : root.t("hintPolkit")

              headerRight: [
                Button {
                  visible: root.hardwareState.privileged_helper === false || root.hardwareState.helper_outdated === true
                  text: root.t("copyCmdBtn")
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  bordered: true
                  selected: true
                  focusable: true
                  enabled: root.helperUpdateCmd !== "" && !copyCmdProc.running
                  onClicked: if (root.helperUpdateCmd !== "") copyCmdProc.running = true
                },
                Button {
                  visible: root.hardwareState.privileged_helper === true
                    && root.hardwareState.helper_outdated !== true
                    && root.hardwareState.polkit_configured === false
                  text: root.t("polkitEnable")
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  bordered: true
                  selected: true
                  focusable: true
                  enabled: !actions.running
                  onClicked: root.call(["polkit-install"], true)
                },
                Button {
                  id: hideBannerBtn
                  text: root.t("dontShowAgain")
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  bordered: true
                  focusable: true
                  onClicked: preferences.hideHelperBanner = true
                  HoverHandler {
                    onHoveredChanged: {
                      if (hovered) root.setHint(root.t("dontShowAgain"), root.t("hintDontShowHelper"), hideBannerBtn)
                      else root.clearHint(hideBannerBtn)
                    }
                  }
                }
              ]

              Text {
                width: parent.width
                visible: root.hardwareState.privileged_helper === false || root.hardwareState.helper_outdated === true
                text: root.t("helperUpdateRequired")
                textFormat: Text.PlainText
                wrapMode: Text.WordWrap
                color: Commons.Color.popups.text
                opacity: 0.85
                font.family: Style.font.family
                font.pixelSize: Style.font.bodySmall
              }
            }

            SectionCard {
              width: parent.width
              visible: root.updateInfo?.update_available === true
              icon: "󰚰"
              title: root.t("updateAvailableTitle").arg(root.updateInfo?.tag ?? "")
              hint: root.t("hintCheckUpdates")
              accentColor: Commons.Color.accent

              headerRight: [
                Button {
                  text: root.t("installUpdateBtn")
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  bordered: true
                  selected: true
                  focusable: true
                  enabled: !actions.running
                  onClicked: root.call(["update-plugin"], false)
                }
              ]
            }

            SectionCard {
              width: parent.width
              visible: root.hardwareState.deps != null && (
                root.hardwareState.deps.asusctl === false
                || (root.hardwareState.gpu_available === true && root.hardwareState.deps.cardwire === false)
                || (root.hardwareState.gpu_available === true && root.hardwareState.deps.cardwire === false && root.hardwareState.deps.supergfxctl === false)
              )
              icon: "󰏗"
              title: root.t("missingDepsTitle")
              hint: root.t("hintMissingDeps")
              accentColor: Commons.Color.warning

              RowLayout {
                width: parent.width
                spacing: Style.spacing.xs

                Button {
                  visible: root.hardwareState.deps?.asusctl === false
                  Layout.fillWidth: true
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  text: root.t("installPkg").arg("asusctl")
                  bordered: true
                  focusable: true
                  enabled: root.writable
                  onClicked: root.call(["install-dep", "asusctl"], true)
                }

                Button {
                  visible: root.hardwareState.gpu_available === true && root.hardwareState.deps?.cardwire === false
                  Layout.fillWidth: true
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  text: root.t("installPkg").arg("Cardwire")
                  bordered: true
                  focusable: true
                  enabled: !actions.running
                  onClicked: root.call(["install-dep-aur", "cardwire"], false)
                }

                Button {
                  visible: root.hardwareState.gpu_available === true && root.hardwareState.deps?.cardwire === false && root.hardwareState.deps?.supergfxctl === false
                  Layout.fillWidth: true
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  text: root.t("installPkg").arg("supergfxctl")
                  bordered: true
                  focusable: true
                  enabled: root.writable
                  onClicked: root.call(["install-dep", "supergfxctl"], true)
                }
              }
            }

            // ===================== OVERVIEW TAB =====================
            Column {
              width: parent.width
              visible: root.tab === "main"
              spacing: Style.spacing.lg

              RowLayout {
                width: parent.width
                spacing: Style.spacing.sm

                MetricTile {
                  label: "CPU"
                  tone: (root.hardwareState.cpu_temp ?? 0) >= 82
                    ? Commons.Color.urgent
                    : (root.hardwareState.cpu_temp ?? 0) >= 70 ? Commons.Color.warning : Commons.Color.accent
                  badge: root.hardwareState.cpu_load != null ? root.reading(root.hardwareState.cpu_load) + "%" : ""
                  value: root.hardwareState.cpu_temp != null ? root.reading(root.hardwareState.cpu_temp) + " °C" : "—"
                  subtext: root.hw.fan_rpms?.cpu != null ? root.reading(root.hw.fan_rpms.cpu) + " RPM" : ""
                  accentValue: (root.hardwareState.cpu_temp ?? 0) >= 82
                }
                MetricTile {
                  label: "GPU"
                  tone: {
                    const rt = root.hardwareState.gpu_state?.runtime
                    if (rt !== "active") return Commons.Color.muted
                    if ((root.hardwareState.gpu_live?.temperature ?? 0) >= 80) return Commons.Color.urgent
                    if ((root.hardwareState.gpu_live?.temperature ?? 0) >= 70) return Commons.Color.warning
                    return Commons.Color.accent
                  }
                  badge: {
                    const rt = root.hardwareState.gpu_state?.runtime
                    const live = root.hardwareState.gpu_live
                    if (rt === "active" && live?.utilization != null) return root.reading(live.utilization) + "%"
                    if (rt === "active") return "D3…"
                    if (rt === "suspended") return "D3"
                    return "Eco"
                  }
                  value: {
                    const rt = root.hardwareState.gpu_state?.runtime
                    const live = root.hardwareState.gpu_live
                    if (rt === "active" && live?.temperature != null) return root.reading(live.temperature) + " °C"
                    return "0 W"
                  }
                  subtext: {
                    const rpm = root.hw.fan_rpms?.gpu != null ? root.reading(root.hw.fan_rpms.gpu) + " RPM" : ""
                    const rt = root.hardwareState.gpu_state?.runtime
                    const live = root.hardwareState.gpu_live
                    if (rt === "active" && live?.power != null) {
                      return (rpm !== "" ? rpm + " · " : "") + root.reading(live.power, 1) + " W"
                    }
                    return rpm
                  }
                  accentValue: (root.hardwareState.gpu_live?.temperature ?? 0) >= 80
                }
                MetricTile {
                  id: batteryTile
                  label: root.hw.ac === false ? root.t("battery") : root.t("ac")
                  tone: root.hw.ac === false
                    ? ((root.hw.battery ?? 100) <= 20 ? Commons.Color.urgent : Commons.Color.warning)
                    : Commons.Color.accent
                  badge: root.hw.battery != null ? root.reading(root.hw.battery) + "%" : ""
                  value: root.hardwareState.total_power_w != null ? root.reading(root.hardwareState.total_power_w, 1) + " W" : "—"
                  subtext: root.activeModeName
                  accentValue: false

                  HoverHandler {
                    onHoveredChanged: {
                      if (hovered) {
                        const body = root.batteryHintBody()
                        if (body !== "") root.setHint(root.t("powerBreakdownTitle"), body, batteryTile)
                      } else {
                        root.clearHint(batteryTile)
                      }
                    }
                  }
                }
              }

              SectionCard {
                width: parent.width
                icon: "󰓅"
                title: root.t("performanceMode")
                hint: root.t("hintPerformanceMode")

                headerRight: [
                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.t("iconsOnly")
                    textFormat: Text.PlainText
                    color: Commons.Color.popups.text
                    opacity: 0.72
                    font.family: Style.font.family
                    font.pixelSize: Style.font.caption
                  },
                  ToggleSwitch {
                    id: iconOnlyToggle
                    anchors.verticalCenter: parent.verticalCenter
                    checked: preferences.iconOnlyModes
                    foreground: Commons.Color.popups.text
                    trackHeight: 16
                    onToggled: preferences.iconOnlyModes = !preferences.iconOnlyModes
                    HoverHandler {
                      onHoveredChanged: {
                        if (hovered) root.setHint(root.t("iconsOnly"), root.t("hintIconsOnly"), iconOnlyToggle)
                        else root.clearHint(iconOnlyToggle)
                      }
                    }
                  }
                ]

                GridLayout {
                  width: parent.width
                  columns: {
                    const count = (root.catalog.modes ?? []).length
                    if (preferences.iconOnlyModes) return Math.min(5, Math.max(1, count))
                    return count === 4 ? 2 : Math.min(3, Math.max(1, count))
                  }
                  columnSpacing: Style.spacing.xs
                  rowSpacing: Style.spacing.xs
                  Repeater {
                    model: root.catalog.modes ?? []
                    delegate: Button {
                      id: ovModeBtn
                      required property var modelData
                      readonly property bool isRunning: modelData.id === root.catalog.mode
                      Layout.fillWidth: true
                      Layout.preferredWidth: 1
                      text: preferences.iconOnlyModes ? root.modeIcon(modelData) : (root.modeIcon(modelData) + "  " + modelData.name)
                      implicitHeight: Style.space(30)
                      fontSize: preferences.iconOnlyModes ? Style.font.body : Style.font.bodySmall
                      selected: isRunning
                      bordered: true
                      focusable: true
                      enabled: root.writable || modelData.builtin
                      onClicked: root.assignMode(modelData, "current")

                      Rectangle {
                        visible: ovModeBtn.isRunning
                        anchors.fill: parent
                        radius: Style.cornerRadius
                        color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.14)
                        border.width: 1
                        border.color: Commons.Color.accent
                      }
                      Rectangle {
                        visible: ovModeBtn.isRunning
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
                          if (hovered) root.setHint(modelData.name, root.modeHint(modelData), ovModeBtn)
                          else root.clearHint(ovModeBtn)
                        }
                      }
                    }
                  }
                }
              }

              SectionCard {
                width: parent.width
                icon: "󰢮"
                title: root.t("gpuMode")
                hint: root.t("hintGpuMode")
                accentColor: root.hardwareState.gpu_state?.runtime === "active" ? Commons.Color.warning : Commons.Color.accent

                headerRight: [
                  Rectangle {
                    id: engineBar
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: enginePills.implicitWidth + Style.space(8)
                    implicitHeight: Style.space(24)
                    radius: Style.cornerRadius
                    color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.05)
                    border.width: 1
                    border.color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

                    HoverHandler {
                      onHoveredChanged: {
                        if (hovered) root.setHint(root.t("gpuEngine"), root.t("hintGpuEngine"), engineBar)
                        else root.clearHint(engineBar)
                      }
                    }

                    Row {
                      id: enginePills
                      anchors.centerIn: parent
                      spacing: Style.space(4)

                      Repeater {
                        model: [{ value: "firmware", label: "FW" }]
                          .concat(root.hardwareState.gpu_state?.cardwire_installed ? [{ value: "cardwire", label: "Cardwire" }] : [])
                          .concat(root.hardwareState.gpu_state?.supergfx_installed ? [{ value: "supergfx", label: "SGX" }] : [])
                        delegate: Rectangle {
                          required property var modelData
                          readonly property bool active: (root.hardwareState.gpu_state?.engine ?? "") === modelData.value
                          implicitWidth: pillText.implicitWidth + Style.space(10)
                          implicitHeight: Style.space(18)
                          radius: Math.max(0, Style.cornerRadius - 2)
                          color: active
                            ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.22)
                            : (pillMouse.containsMouse ? Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.08) : "transparent")
                          border.width: active ? 1 : 0
                          border.color: Commons.Color.accent

                          Text {
                            id: pillText
                            anchors.centerIn: parent
                            text: modelData.label
                            textFormat: Text.PlainText
                            color: active ? Commons.Color.accent : Commons.Color.popups.text
                            opacity: active ? 1.0 : 0.72
                            font.family: Style.font.family
                            font.pixelSize: Style.font.caption
                            font.bold: active
                          }
                          MouseArea {
                            id: pillMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: root.writable
                            cursorShape: root.writable ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: if (!active) root.call(["gpu-engine", modelData.value], true)
                          }
                        }
                      }
                    }
                  }
                ]

                RowLayout {
                  width: parent.width
                  spacing: Style.spacing.xs
                  Repeater {
                    model: root.hardwareState.gpu_state?.choices ?? []
                    delegate: Button {
                      id: gpuBtn
                      required property var modelData
                      Layout.fillWidth: true
                      Layout.preferredWidth: 1
                      text: root.gpuModeName(modelData.mode)
                      implicitHeight: Style.space(30)
                      fontSize: Style.font.bodySmall
                      selected: root.activeGpuMode === modelData.mode
                      enabled: modelData.available && (root.writable
                        || root.hw.gpu_backend === "supergfxd" && ["eco", "standard"].includes(modelData.mode))
                      focusable: true
                      bordered: true
                      opacity: enabled ? 1 : 0.45
                      onClicked: {
                        if (root.writable) root.call(["gpu-select", modelData.mode], true)
                        else root.call(["gpu-mode", modelData.mode === "eco" ? "integrated" : "hybrid"], false)
                      }
                      HoverHandler {
                        onHoveredChanged: {
                          if (hovered) {
                            root.setHint(
                              root.gpuModeName(modelData.mode),
                              root.gpuModeHint(modelData.mode) + (modelData.reason ? "\n\n" + modelData.reason : ""),
                              gpuBtn
                            )
                          } else {
                            root.clearHint(gpuBtn)
                          }
                        }
                      }
                    }
                  }
                }

                Rectangle {
                  width: parent.width
                  implicitHeight: gpuLiveRow.implicitHeight + Style.spacing.xs * 2
                  radius: Style.cornerRadius
                  color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.04)
                  border.width: 1
                  border.color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.12)

                  RowLayout {
                    id: gpuLiveRow
                    anchors.fill: parent
                    anchors.margins: Style.spacing.xs
                    spacing: Style.spacing.xs

                    Rectangle {
                      width: Style.space(7)
                      height: Style.space(7)
                      radius: width / 2
                      color: root.hardwareState.gpu_state?.runtime === "active" ? Commons.Color.warning : Commons.Color.accent
                    }

                    Text {
                      Layout.fillWidth: true
                      textFormat: Text.PlainText
                      elide: Text.ElideRight
                      color: Commons.Color.popups.text
                      opacity: 0.82
                      font.family: Style.font.family
                      font.pixelSize: Style.font.caption
                      text: {
                        const rt = root.hardwareState.gpu_state?.runtime
                        const live = root.hardwareState.gpu_live
                        if (rt === "active" && live) {
                          return (live.name ?? "NVIDIA GPU").replace(/^NVIDIA GeForce /i, "")
                        }
                        if (rt === "active" || rt === "suspended") return root.t("gpuStatusSleeping")
                        return root.t("gpuStatusOff")
                      }
                    }

                    Text {
                      textFormat: Text.PlainText
                      color: root.hardwareState.gpu_state?.runtime === "active" ? Commons.Color.warning : Commons.Color.accent
                      font.family: Style.font.family
                      font.pixelSize: Style.font.caption
                      font.bold: true
                      text: {
                        const rt = root.hardwareState.gpu_state?.runtime
                        const live = root.hardwareState.gpu_live
                        if (rt === "active" && live) {
                          return root.t("gpuReadings")
                            .arg(live.power == null ? "—" : root.reading(live.power, 1))
                            .arg(live.temperature == null ? "—" : root.reading(live.temperature))
                            .arg(live.clock == null ? "—" : root.reading(live.clock))
                        }
                        return "0 W"
                      }
                    }
                  }
                }

                RowLayout {
                  width: parent.width
                  spacing: Style.spacing.xs

                  Text {
                    text: root.t("igpuSleepLabel")
                    textFormat: Text.PlainText
                    color: Commons.Color.popups.text
                    opacity: 0.82
                    font.family: Style.font.family
                    font.pixelSize: Style.font.caption
                  }
                  InfoHint {
                    title: root.t("igpuSleepLabel")
                    hint: root.t("hintIgpuSleep")
                  }
                  Item { Layout.fillWidth: true; height: 1 }
                  ToggleSwitch {
                    checked: root.hw.igpu_only === true
                    enabled: !actions.running
                    foreground: Commons.Color.popups.text
                    trackHeight: 16
                    onToggled: root.call(["igpu-only", root.hw.igpu_only === true ? "off" : "on"], false)
                  }
                }

                Column {
                  visible: root.hardwareState.gpu_state?.engine === "cardwire" && root.activeGpuMode === "smart"
                  width: parent.width
                  spacing: Style.spacing.xs

                  PanelSeparator { width: parent.width }

                  RowLayout {
                    width: parent.width
                    spacing: Style.spacing.xs

                    Text {
                      text: root.t("smartAppsTitle")
                      textFormat: Text.PlainText
                      color: Commons.Color.popups.text
                      opacity: 0.85
                      font.family: Style.font.family
                      font.pixelSize: Style.font.caption
                      font.bold: true
                    }
                    InfoHint {
                      title: root.t("smartAppsTitle")
                      hint: root.t("hintSmartApps")
                    }
                    Item { Layout.fillWidth: true; height: 1 }
                  }

                  Repeater {
                    model: root.hardwareState.gpu_state?.smart_apps ?? []
                    delegate: RowLayout {
                      required property var modelData
                      width: parent.width
                      spacing: Style.spacing.xs

                      Text {
                        Layout.fillWidth: true
                        text: modelData.name
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        color: Commons.Color.popups.text
                        font.family: Style.font.family
                        font.pixelSize: Style.font.bodySmall
                      }
                      Text {
                        text: modelData.allowed ? "RTX" : "iGPU"
                        textFormat: Text.PlainText
                        color: modelData.allowed ? Commons.Color.accent : Commons.Color.muted
                        font.family: Style.font.family
                        font.pixelSize: Style.font.caption
                        font.bold: true
                      }
                      ToggleSwitch {
                        checked: modelData.allowed === true
                        enabled: !actions.running
                        foreground: Commons.Color.popups.text
                        trackHeight: 16
                        onToggled: root.call(["smart-app", modelData.id, modelData.allowed ? "block" : "allow"], false)
                      }
                    }
                  }

                  RowLayout {
                    width: parent.width
                    spacing: Style.spacing.xs

                    TextField {
                      id: smartAppInput
                      Layout.fillWidth: true
                      placeholderText: root.t("smartAppPlaceholder")
                      maximumLength: 80
                      enabled: !actions.running
                      onAccepted: if (text.trim() !== "") {
                        root.call(["smart-app", text.trim(), "allow"], false)
                        clear()
                      }
                    }
                    Button {
                      text: root.t("addSmartApp")
                      implicitHeight: Style.space(28)
                      fontSize: Style.font.bodySmall
                      bordered: true
                      focusable: true
                      enabled: !actions.running && smartAppInput.text.trim() !== ""
                      onClicked: {
                        root.call(["smart-app", smartAppInput.text.trim(), "allow"], false)
                        smartAppInput.clear()
                      }
                    }
                  }
                }
              }

              SectionCard {
                width: parent.width
                visible: root.hw.adaptive_backlight != null
                icon: "󰃠"
                title: root.t("adaptiveBacklight")
                hint: root.t("hintAdaptiveBacklight")
                accentColor: (root.hw.adaptive_backlight ?? 0) > 0 ? Commons.Color.accent : Commons.Color.muted

                headerRight: [
                  Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: abmPills.implicitWidth + Style.space(6)
                    implicitHeight: Style.space(24)
                    radius: Style.cornerRadius
                    color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.05)
                    border.width: 1
                    border.color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

                    Row {
                      id: abmPills
                      anchors.centerIn: parent
                      spacing: Style.space(3)

                      Repeater {
                        model: [
                          { value: "0", label: root.t("off") },
                          { value: "1", label: "1" },
                          { value: "2", label: "2" },
                          { value: "3", label: "3" },
                          { value: "4", label: "4" }
                        ]
                        delegate: Rectangle {
                          required property var modelData
                          required property int index
                          readonly property bool active: (root.hw.adaptive_backlight ?? -1) === index
                          implicitWidth: Math.max(Style.space(22), abmPillText.implicitWidth + Style.space(8))
                          implicitHeight: Style.space(18)
                          radius: Math.max(0, Style.cornerRadius - 2)
                          color: active
                            ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.22)
                            : (abmPillMouse.containsMouse ? Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.08) : "transparent")
                          border.width: active ? 1 : 0
                          border.color: Commons.Color.accent

                          Text {
                            id: abmPillText
                            anchors.centerIn: parent
                            text: modelData.label
                            textFormat: Text.PlainText
                            color: active ? Commons.Color.accent : Commons.Color.popups.text
                            opacity: active ? 1.0 : 0.72
                            font.family: Style.font.family
                            font.pixelSize: Style.font.caption
                            font.bold: active
                          }
                          MouseArea {
                            id: abmPillMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: root.writable
                            cursorShape: root.writable ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: if (!active) root.call(["adaptive-backlight", modelData.value], true)
                          }
                        }
                      }
                    }
                  }
                ]
              }

              SectionCard {
                width: parent.width
                visible: root.hw.aura === true
                icon: "󰌌"
                title: root.t("keyboardBrightness")
                hint: root.t("hintKeyboardBrightness")
                accentColor: Commons.Color.muted

                headerRight: [
                  Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: kbdPills.implicitWidth + Style.space(6)
                    implicitHeight: Style.space(24)
                    radius: Style.cornerRadius
                    color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.05)
                    border.width: 1
                    border.color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

                    Row {
                      id: kbdPills
                      anchors.centerIn: parent
                      spacing: Style.space(3)

                      Repeater {
                        model: [
                          { value: "off", label: root.t("off") },
                          { value: "low", label: "1" },
                          { value: "med", label: "2" },
                          { value: "high", label: "3" }
                        ]
                        delegate: Rectangle {
                          required property var modelData
                          required property int index
                          readonly property bool active: (root.hw.keyboard ?? -1) === index
                          implicitWidth: Math.max(Style.space(24), kbdPillText.implicitWidth + Style.space(10))
                          implicitHeight: Style.space(18)
                          radius: Math.max(0, Style.cornerRadius - 2)
                          color: active
                            ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.22)
                            : (kbdPillMouse.containsMouse ? Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.08) : "transparent")
                          border.width: active ? 1 : 0
                          border.color: Commons.Color.accent

                          Text {
                            id: kbdPillText
                            anchors.centerIn: parent
                            text: modelData.label
                            textFormat: Text.PlainText
                            color: active ? Commons.Color.accent : Commons.Color.popups.text
                            opacity: active ? 1.0 : 0.72
                            font.family: Style.font.family
                            font.pixelSize: Style.font.caption
                            font.bold: active
                          }
                          MouseArea {
                            id: kbdPillMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: !actions.running
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.call(["keyboard", modelData.value], false)
                          }
                        }
                      }
                    }
                  }
                ]
              }

              SectionCard {
                width: parent.width
                visible: root.hw.charge_limit != null
                icon: "󰁹"
                title: root.t("batteryStatus").arg(root.reading(root.hw.battery ?? 0))
                hint: root.t("hintBatteryCharge")
                accentColor: root.hw.ac === false ? Commons.Color.warning : Commons.Color.accent

                headerRight: [
                  Button {
                    id: chargeOnceBtn
                    visible: root.hw.asusctl === true
                    text: root.t("chargeOnce")
                    implicitHeight: Style.space(28)
                    fontSize: Style.font.bodySmall
                    bordered: true
                    focusable: true
                    onClicked: root.call(["charge-once"], false)
                    HoverHandler {
                      onHoveredChanged: {
                        if (hovered) root.setHint(root.t("chargeOnce"), root.t("hintChargeOnce"), chargeOnceBtn)
                        else root.clearHint(chargeOnceBtn)
                      }
                    }
                  }
                ]

                LimitRow {
                  width: parent.width
                  label: root.t("charge")
                  hint: root.t("hintBatteryCharge")
                  unit: "%"
                  currentPrefix: root.t("currentValue")
                  applyLabel: root.applyLabel
                  limits: root.hw.charge_limit != null ? root.range(root.hw.charge_limit, 40, 100) : null
                  writable: root.hw.asusctl === true && !actions.running
                  onApply: value => root.call(["charge", value], false)
                }
              }
            }

            // ===================== KEYBOARD TAB =====================
            Column {
              width: parent.width
              visible: root.tab === "keyboard"
              spacing: Style.spacing.lg

              SectionCard {
                id: auraEffect
                width: parent.width
                visible: (root.hw.aura_modes?.length ?? 0) > 0
                icon: "󰌌"
                title: root.t("lightingEffect")
                hint: root.t("hintAuraLighting")

                RowLayout {
                  width: parent.width
                  spacing: Style.spacing.sm

                  Dropdown {
                    Layout.fillWidth: true
                    Layout.preferredWidth: 2
                    showLabel: false
                    rowHeight: Style.space(28)
                    popupRowHeight: Style.space(26)
                    value: root.effect
                    options: (root.hw.aura_modes ?? []).concat(
                      (root.hw.aura_modes ?? []).includes("static") ? ["temperature", "battery", "power", "gpu"] : []
                    ).map(effect => ({ value: effect, label: root.t(effect) }))
                    onChanged: value => root.effect = value
                  }
                  Dropdown {
                    visible: !["static", "pulse", "comet", "flash", "temperature", "battery", "power", "gpu"].includes(root.effect)
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    showLabel: false
                    rowHeight: Style.space(28)
                    popupRowHeight: Style.space(26)
                    value: root.auraSpeed
                    options: [
                      { value: "slow", label: root.t("speedSlow") },
                      { value: "normal", label: root.t("speedNormal") },
                      { value: "fast", label: root.t("speedFast") }
                    ]
                    onChanged: value => root.auraSpeed = value
                  }
                }

                Flow {
                  width: parent.width
                  spacing: Style.spacing.sm

                  Row {
                    spacing: Style.spacing.xs
                    visible: !["rainbow-cycle", "rainbow-wave", "rain", "temperature", "battery", "power", "gpu"].includes(root.effect)
                    Rectangle {
                      width: Style.space(28)
                      height: Style.space(28)
                      anchors.verticalCenter: parent.verticalCenter
                      radius: Style.cornerRadius
                      color: root.hexColor(colorOne.text, "#44BAFF")
                      border.width: 1
                      border.color: Commons.Color.popups.border
                    }
                    TextField {
                      id: colorOne
                      width: Style.space(86)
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
                      radius: Style.cornerRadius
                      color: root.hexColor(colorTwo.text, "#FFD044")
                      border.width: 1
                      border.color: Commons.Color.popups.border
                    }
                    TextField {
                      id: colorTwo
                      width: Style.space(86)
                      placeholderText: "FFD044"
                    }
                  }
                  Button {
                    text: root.applyLabel
                    implicitHeight: Style.space(28)
                    fontSize: Style.font.bodySmall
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
                    implicitHeight: Style.space(28)
                    fontSize: Style.font.bodySmall
                    bordered: true
                    focusable: true
                    onClicked: root.call(["aura-auto", "off"], true)
                  }
                }
              }

              SectionCard {
                width: parent.width
                visible: (root.hw.aura_zones?.length ?? 0) > 0
                icon: "󰏘"
                title: root.t("auraZones")
                hint: root.t("hintAuraZones")

                Row {
                  spacing: Style.spacing.sm
                  ButtonGroup {
                    value: root.auraZone
                    options: (root.hw.aura_zones ?? []).map(zone => ({
                      value: String(zone), label: root.reading(zone)
                    }))
                    onChanged: value => root.auraZone = value
                  }
                  Rectangle {
                    width: Style.space(28)
                    height: Style.space(28)
                    anchors.verticalCenter: parent.verticalCenter
                    radius: Style.cornerRadius
                    color: root.hexColor(zoneColor.text, "#44BAFF")
                    border.width: 1
                    border.color: Commons.Color.popups.border
                  }
                  TextField {
                    id: zoneColor
                    width: Style.space(90)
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

              SectionCard {
                width: parent.width
                visible: root.hardwareState.privileged_helper === true && auraEffect.visible
                icon: "󰏘"
                title: root.t("auraProfiles")
                hint: root.t("hintAuraProfiles")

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
                    implicitHeight: Style.space(28)
                    fontSize: Style.font.bodySmall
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
                    spacing: Style.spacing.xs
                    Button {
                      text: modelData.name
                      implicitHeight: Style.space(28)
                      fontSize: Style.font.bodySmall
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
                    PanelActionButton {
                      iconText: "󰆴"
                      tooltipText: root.t("delete")
                      bordered: true
                      focusable: true
                      enabled: root.writable
                      onClicked: root.call(["aura-profile-delete", modelData.name], true)
                    }
                  }
                }
              }

              SectionCard {
                width: parent.width
                visible: root.hardwareState.privileged_helper === true
                icon: "󰌏"
                title: root.t("specialKeys")
                hint: root.t("hintSpecialKeys")

                RowLayout {
                  width: parent.width
                  spacing: Style.spacing.sm

                  Dropdown {
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    rowHeight: Style.space(28)
                    popupRowHeight: Style.space(26)
                    label: root.t("rogKey")
                    enabled: root.writable
                    opacity: enabled ? 1 : 0.55
                    value: root.hardwareState.keys?.rog_key ?? "open"
                    options: [
                      { value: "open", label: root.t("keyOpen") },
                      { value: "next", label: root.t("keyNext") },
                      { value: "none", label: root.t("keyNone") }
                    ]
                    onChanged: value => root.call(["rog-key", value], true)
                  }
                  Dropdown {
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    rowHeight: Style.space(28)
                    popupRowHeight: Style.space(26)
                    label: root.t("fanKey")
                    enabled: root.writable
                    opacity: enabled ? 1 : 0.55
                    value: root.hardwareState.keys?.fan_key ?? "none"
                    options: [
                      { value: "next", label: root.t("keyNext") },
                      { value: "none", label: root.t("keyNone") }
                    ]
                    onChanged: value => root.call(["fan-key", value], true)
                  }
                }
              }
            }

            // ===================== SHARED MODE EDITOR (FANS / POWER — AT TOP) =====================
            ModeEditor {
              id: editor
              width: parent.width
              visible: root.modePage
              catalog: root.catalog
              detail: root.modeDetail
              hardware: root.hardwareState
              strings: tr
              selectedMode: root.editId
              iconOnlyModes: preferences.iconOnlyModes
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

            // ===================== FAN DUST PURGE (BOTTOM OF FANS TAB) =====================
            SectionCard {
              width: parent.width
              visible: root.tab === "fans" && (root.hw.fans?.length ?? 0) > 0
              icon: "󰈐"
              title: root.t("fanPurge")
              hint: root.t("hintFanPurge")
              accentColor: root.purgeRemaining > 0 ? Commons.Color.warning : Commons.Color.accent

              RowLayout {
                width: parent.width
                spacing: Style.spacing.xs

                Repeater {
                  model: [20, 30, 60]
                  delegate: Button {
                    required property int modelData
                    Layout.preferredWidth: Style.space(52)
                    implicitHeight: Style.space(28)
                    fontSize: Style.font.bodySmall
                    text: root.t("fanPurgeSeconds").arg(modelData)
                    selected: root.purgeDuration === modelData
                    bordered: true
                    focusable: true
                    enabled: !actions.running
                    onClicked: root.purgeDuration = modelData
                  }
                }

                Button {
                  id: purgeBtn
                  Layout.fillWidth: true
                  implicitHeight: Style.space(28)
                  fontSize: Style.font.bodySmall
                  text: root.purgeRemaining > 0
                    ? ("󰈐  " + root.t("fanPurgeSeconds").arg(root.purgeRemaining))
                    : ("󰈐  " + root.t("fanPurgeBtn"))
                  selected: root.purgeRemaining > 0
                  bordered: true
                  focusable: true
                  enabled: root.writable
                  onClicked: root.call(["fan-purge", root.purgeDuration], true)
                  HoverHandler {
                    onHoveredChanged: {
                      if (hovered) root.setHint(root.t("fanPurge"), root.t("hintFanPurge"), purgeBtn)
                      else root.clearHint(purgeBtn)
                    }
                  }
                }
              }
            }

            // ===================== POWER AUTO MODES (BOTTOM OF POWER TAB) =====================
            SectionCard {
              width: parent.width
              visible: root.tab === "power"
              icon: "󰚥"
              title: root.t("autoPowerModes")
              hint: root.t("hintAutoPowerModes")

              RowLayout {
                width: parent.width
                spacing: Style.spacing.sm

                Dropdown {
                  Layout.fillWidth: true
                  Layout.preferredWidth: 1
                  rowHeight: Style.space(28)
                  popupRowHeight: Style.space(26)
                  label: root.t("pluggedIn") + (root.hw.ac === true ? " · " + root.t("inUse") : "")
                  enabled: !actions.running
                  value: String(root.catalog.mode_ac ?? "")
                  options: (root.catalog.modes ?? []).filter(m => m.builtin || root.writable)
                    .map(m => ({ value: String(m.id), label: m.name }))
                  onChanged: value => root.assignMode((root.catalog.modes ?? []).find(m => m.id === Number(value)), "ac")
                }

                Dropdown {
                  Layout.fillWidth: true
                  Layout.preferredWidth: 1
                  rowHeight: Style.space(28)
                  popupRowHeight: Style.space(26)
                  label: root.t("onBattery") + (root.hw.ac === false ? " · " + root.t("inUse") : "")
                  enabled: !actions.running
                  value: String(root.catalog.mode_battery ?? "")
                  options: (root.catalog.modes ?? []).filter(m => m.builtin || root.writable)
                    .map(m => ({ value: String(m.id), label: m.name }))
                  onChanged: value => root.assignMode((root.catalog.modes ?? []).find(m => m.id === Number(value)), "battery")
                }
              }
            }
          }
        }

        RowLayout {
          id: editorFooter
          visible: root.modePage && editor.dirty
          Layout.fillWidth: true
          spacing: Style.spacing.sm

          Text {
            Layout.fillWidth: true
            text: root.t("unsavedChanges")
            textFormat: Text.PlainText
            color: Commons.Color.accent
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
            font.bold: true
          }

          Button {
            text: root.t("discard")
            implicitHeight: Style.space(28)
            fontSize: Style.font.bodySmall
            bordered: true
            focusable: true
            enabled: editor.editable
            onClicked: editor.discard()
          }

          Button {
            text: root.applyLabel
            Layout.minimumWidth: Style.space(88)
            implicitHeight: Style.space(28)
            fontSize: Style.font.bodySmall
            bordered: true
            selected: true
            enabled: editor.editable
            focusable: true
            onClicked: editor.submit()
          }
        }

        Rectangle {
          id: feedbackBanner
          Layout.fillWidth: true
          visible: (root.statusKey !== "" && root.statusKey !== "fanInfo")
            || root.hardwareState.privileged_helper === false
          implicitHeight: feedback.implicitHeight + Style.spacing.xs * 2
          radius: Style.cornerRadius
          color: Style.selectedFillFor(Commons.Color.popups.text,
            root.failed ? Commons.Color.urgent : Commons.Color.accent)
          border.width: 1
          border.color: root.failed ? Commons.Color.urgent : Commons.Color.popups.border

          Text {
            id: feedback
            anchors.fill: parent
            anchors.margins: Style.spacing.xs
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

  // Side Victoria-style tooltip anchored cleanly to the LEFT of the panel beside the hovered block.
  PopupWindow {
    id: hintPopup
    visible: root.opened && root.hintBody !== ""
    color: "transparent"
    implicitWidth: Style.space(300)
    implicitHeight: hintCol.implicitHeight + Style.spacing.md * 2 + 2

    anchor {
      window: popout
      adjustment: PopupAdjustment.Slide
      edges: Edges.Top | Edges.Left
      gravity: Edges.Bottom | Edges.Left
      rect.x: root.hintX
      rect.y: Math.max(Style.space(8), Math.min(root.hintY, Math.max(Style.space(8), popout.height - hintPopup.implicitHeight - Style.space(8))))
      rect.width: 1
      rect.height: 1
    }

    Rectangle {
      anchors.fill: parent
      radius: Style.cornerRadius
      color: Commons.Color.tooltip.background
      border.width: 1
      border.color: Commons.Color.accent

      Column {
        id: hintCol
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: Style.spacing.md
        spacing: Style.spacing.xs

        Text {
          visible: root.hintTitle !== ""
          width: parent.width
          text: root.hintTitle
          textFormat: Text.PlainText
          color: Commons.Color.accent
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
          font.bold: true
        }
        Text {
          width: parent.width
          text: root.hintBody
          textFormat: Text.PlainText
          wrapMode: Text.WordWrap
          color: Commons.Color.tooltip.text
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
        }
      }
    }
  }
}
