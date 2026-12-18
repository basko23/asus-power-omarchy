import QtQuick
import qs.Commons
import qs.Commons as Commons

// 8-point temperature/duty curve editor. Curves are staged until Apply.
Item {
  id: root
  property string title: ""
  property var curve: null
  property var safety: ({})
  property bool editable: false
  property color lineColor: Commons.Color.accent
  signal changed(var curve)

  readonly property real marginLeft: Style.space(40)
  readonly property real marginRight: Style.space(14)
  readonly property real marginTop: Style.space(32)
  readonly property real marginBottom: Style.space(26)
  readonly property real plotWidth: Math.max(1, width - marginLeft - marginRight)
  readonly property real plotHeight: Math.max(1, height - marginTop - marginBottom)
  readonly property int firstTemp: safety.fan_temp_min ?? 20
  readonly property int lastTemp: safety.fan_full_temp ?? 95
  property int point: -1
  property int hoveredPoint: -1
  property var dragCurve: null
  property bool fineStep: false
  readonly property int dragStep: fineStep ? 1 : 5
  readonly property bool dragging: point >= 0
  signal draggingChangedByUser(bool active)

  implicitHeight: Style.space(212)
  visible: !!(curve && curve.length === 16)

  function xFor(value) {
    const clamped = Math.max(firstTemp, Math.min(lastTemp, value))
    return marginLeft + (clamped - firstTemp) * plotWidth / (lastTemp - firstTemp)
  }
  function yFor(value) {
    const clamped = Math.max(0, Math.min(100, value))
    return marginTop + (100 - clamped) * plotHeight / 100
  }
  function floorFor(index, temperature) {
    return Math.min(100, (safety.fan_min_duty ?? 0)
      + 2 * Math.max(0, temperature - (safety.fan_ramp_start ?? 75)))
  }
  function updatePoint(x, y) {
    // Recompute from the original so reversing a drag also restores later points.
    const points = root.curve.slice()
    const step = root.dragStep
    const rawTemp = root.firstTemp + (x - root.marginLeft) * (root.lastTemp - root.firstTemp) / root.plotWidth
    const rawDuty = 100 - (y - root.marginTop) * 100 / root.plotHeight
    const temp = Math.round(rawTemp / step) * step
    const duty = Math.round(rawDuty / step) * step
    const minGap = root.fineStep ? 1 : 2
    // Firmware can leave just 1 °C between neighbours, even in coarse mode.
    const minTemp = point === 0 ? root.firstTemp : Math.min(points[point], points[point - 1] + minGap)
    const maxTemp = point === 7 ? root.lastTemp : Math.max(points[point], points[point + 1] - minGap)
    points[point] = Math.max(minTemp, Math.min(maxTemp, temp))
    const lower = Math.max(root.floorFor(point, points[point]), point === 0 ? 0 : points[point + 7])
    const upper = point === 7 ? 100 : points[point + 9]
    points[point + 8] = Math.max(lower, Math.min(upper, duty))
    for (let i = point + 1; i < 8; ++i) {
      points[i + 8] = Math.max(points[i + 8], root.floorFor(i, points[i]), points[i + 7])
    }
    root.dragCurve = points
  }

  function cancelDrag() {
    dragCurve = null
    point = -1
  }

  onDraggingChanged: draggingChangedByUser(dragging)
  onCurveChanged: {
    if (dragging) cancelDrag()
    graph.requestPaint()
  }
  onDragCurveChanged: graph.requestPaint()
  onTitleChanged: graph.requestPaint()
  onLineColorChanged: graph.requestPaint()
  onPointChanged: graph.requestPaint()
  onHoveredPointChanged: graph.requestPaint()
  onWidthChanged: graph.requestPaint()
  onHeightChanged: graph.requestPaint()
  onEditableChanged: {
    if (!editable && dragging) cancelDrag()
    graph.requestPaint()
  }
  onVisibleChanged: {
    if (!visible) {
      hoveredPoint = -1
      if (dragging) cancelDrag()
    }
  }

  Connections {
    target: Commons.Color
    function onForegroundChanged() { graph.requestPaint() }
    function onBackgroundChanged() { graph.requestPaint() }
    function onAccentChanged() { graph.requestPaint() }
  }
  Connections {
    target: Style
    function onFontChanged() { graph.requestPaint() }
  }

  Rectangle {
    anchors.fill: parent
    radius: Style.cornerRadius
    color: Style.selectedFillFor(Commons.Color.popups.text, Commons.Color.accent)
    border.width: 1
    border.color: Commons.Color.popups.border
    opacity: root.editable ? 0.55 : 0.35
  }

  Canvas {
    id: graph
    anchors.fill: parent
    onPaint: {
      const ctx = getContext("2d")
      ctx.reset()
      const fg = Commons.Color.popups.text
      ctx.font = "bold " + Style.font.bodySmall + "px " + Style.font.family
      ctx.fillStyle = fg
      ctx.textAlign = "left"
      ctx.fillText(root.title, root.marginLeft, Style.space(19))

      const leftX = Math.floor(root.marginLeft) + 0.5
      const rightX = Math.floor(root.width - root.marginRight) + 0.5
      const topY = Math.floor(root.marginTop) + 0.5
      const bottomY = Math.floor(root.yFor(0)) + 0.5

      ctx.font = Style.font.caption + "px " + Style.font.family
      ctx.lineWidth = 1
      ctx.textAlign = "right"
      for (let duty = 0; duty <= 100; duty += 10) {
        const y = Math.floor(root.yFor(duty)) + 0.5
        const isMajor = duty % 20 === 0
        ctx.strokeStyle = Qt.rgba(fg.r, fg.g, fg.b, isMajor ? 0.22 : 0.08)
        ctx.beginPath()
        ctx.moveTo(leftX, y)
        ctx.lineTo(rightX, y)
        ctx.stroke()
        if (isMajor) {
          ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.72)
          ctx.fillText(duty + "%", root.marginLeft - Style.space(6), y + Style.space(3))
        }
      }
      ctx.textAlign = "center"
      for (let temp = root.firstTemp; temp <= root.lastTemp; temp += 5) {
        const x = Math.floor(root.xFor(temp)) + 0.5
        const isMajor = (temp - root.firstTemp) % 15 === 0
        ctx.strokeStyle = Qt.rgba(fg.r, fg.g, fg.b, isMajor ? 0.22 : 0.08)
        ctx.beginPath()
        ctx.moveTo(x, topY)
        ctx.lineTo(x, bottomY)
        ctx.stroke()
        if (isMajor) {
          ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.72)
          ctx.fillText(temp + "°", x, bottomY + Style.space(15))
        }
      }
      // Crisp outer frame aligned exactly to the grid
      ctx.strokeStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.28)
      ctx.strokeRect(leftX, topY, rightX - leftX, bottomY - topY)

      const points = root.dragCurve ?? root.curve
      if (!points || points.length !== 16) return

      // Subtle shaded area under the curve
      ctx.beginPath()
      ctx.moveTo(root.xFor(points[0]), root.yFor(0))
      for (let i = 0; i < 8; ++i) {
        ctx.lineTo(root.xFor(points[i]), root.yFor(points[i + 8]))
      }
      ctx.lineTo(root.xFor(points[7]), root.yFor(0))
      ctx.closePath()
      ctx.fillStyle = Qt.rgba(root.lineColor.r, root.lineColor.g, root.lineColor.b, root.editable ? 0.14 : 0.08)
      ctx.fill()

      // Curve line
      ctx.strokeStyle = root.lineColor
      ctx.lineWidth = Style.space(2)
      ctx.beginPath()
      for (let i = 0; i < 8; ++i) {
        const x = root.xFor(points[i]), y = root.yFor(points[i + 8])
        if (i === 0) ctx.moveTo(x, y)
        else ctx.lineTo(x, y)
      }
      ctx.stroke()

      // Control points
      const activeIdx = root.point >= 0 ? root.point : root.hoveredPoint
      for (let i = 0; i < 8; ++i) {
        const px = root.xFor(points[i])
        const py = root.yFor(points[i + 8])
        const isHot = i === activeIdx
        if (isHot) {
          ctx.fillStyle = Qt.rgba(root.lineColor.r, root.lineColor.g, root.lineColor.b, 0.28)
          ctx.beginPath()
          ctx.arc(px, py, Style.space(8), 0, Math.PI * 2)
          ctx.fill()
        }
        ctx.fillStyle = i === root.point ? fg : root.lineColor
        ctx.beginPath()
        ctx.arc(px, py, Style.space(isHot ? 5 : 4), 0, Math.PI * 2)
        ctx.fill()
      }

      if (activeIdx >= 0) {
        const readout = Commons.I18n.formatNumber(points[activeIdx], 0) + " °C  ·  "
          + Commons.I18n.formatNumber(points[activeIdx + 8], 0) + "%"
        const rightPad = root.editable ? (root.marginRight + stepPill.width + Style.space(8)) : root.marginRight
        ctx.fillStyle = root.lineColor
        ctx.textAlign = "right"
        ctx.font = "bold " + Style.font.bodySmall + "px " + Style.font.family
        // The point tooltip still shows these values when the header is narrow.
        if (ctx.measureText(root.title).width + Style.spacing.lg + ctx.measureText(readout).width <= root.width - rightPad - root.marginLeft)
          ctx.fillText(readout, root.width - rightPad, Style.space(19))
      }
    }
  }

  Rectangle {
    id: stepPill
    visible: root.editable
    z: 15
    anchors.top: parent.top
    anchors.topMargin: Style.space(6)
    anchors.right: parent.right
    anchors.rightMargin: root.marginRight
    implicitWidth: stepPillText.implicitWidth + Style.space(12)
    implicitHeight: Style.space(20)
    radius: Math.max(2, Style.cornerRadius - 2)
    color: root.fineStep
      ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.22)
      : (stepPillMouse.containsMouse
        ? Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.12)
        : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.06))
    border.width: 1
    border.color: root.fineStep
      ? Commons.Color.accent
      : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.18)

    Text {
      id: stepPillText
      anchors.centerIn: parent
      text: root.fineStep ? "±1" : "±5"
      textFormat: Text.PlainText
      color: root.fineStep ? Commons.Color.accent : Commons.Color.popups.text
      font.family: Style.font.family
      font.pixelSize: Style.font.caption
      font.bold: true
    }

    MouseArea {
      id: stepPillMouse
      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onClicked: root.fineStep = !root.fineStep
    }
  }

  Rectangle {
    id: pointTooltip
    readonly property var pts: root.dragCurve ?? root.curve
    readonly property int activeIdx: root.point >= 0 ? root.point : root.hoveredPoint
    readonly property bool hasPoint: activeIdx >= 0 && pts && pts.length === 16
    visible: hasPoint
    z: 10
    implicitWidth: tooltipText.implicitWidth + Style.space(12)
    implicitHeight: tooltipText.implicitHeight + Style.space(8)
    radius: Math.max(2, Style.cornerRadius - 2)
    color: Commons.Color.tooltip.background
    border.width: 1
    border.color: root.lineColor
    x: {
      if (!hasPoint) return 0
      const px = root.xFor(pts[activeIdx])
      return Math.max(root.marginLeft, Math.min(root.width - root.marginRight - width, px - width / 2))
    }
    y: {
      if (!hasPoint) return 0
      const py = root.yFor(pts[activeIdx + 8])
      const above = py - height - Style.space(10)
      return above < root.marginTop ? py + Style.space(10) : above
    }

    Text {
      id: tooltipText
      anchors.centerIn: parent
      text: pointTooltip.hasPoint
        ? (Commons.I18n.formatNumber(pointTooltip.pts[pointTooltip.activeIdx], 0) + " °C  ·  "
          + Commons.I18n.formatNumber(pointTooltip.pts[pointTooltip.activeIdx + 8], 0) + "%")
        : ""
      textFormat: Text.PlainText
      color: Commons.Color.tooltip.text
      font.family: Style.font.family
      font.pixelSize: Style.font.caption
      font.bold: true
    }
  }

  MouseArea {
    anchors.fill: parent
    hoverEnabled: true
    acceptedButtons: root.editable ? Qt.LeftButton : Qt.NoButton
    preventStealing: root.editable && (root.dragging || root.hoveredPoint >= 0)
    cursorShape: !root.editable ? Qt.ArrowCursor
      : root.point >= 0 ? Qt.ClosedHandCursor
      : root.hoveredPoint >= 0 ? Qt.OpenHandCursor : Qt.ArrowCursor

    function findNearest(x, y) {
      const pts = root.dragCurve ?? root.curve
      if (!pts || pts.length !== 16) return -1
      let nearest = -1
      let distance = Style.space(22)
      for (let i = 0; i < 8; ++i) {
        const d = Math.hypot(x - root.xFor(pts[i]), y - root.yFor(pts[i + 8]))
        if (d <= distance) { nearest = i; distance = d }
      }
      return nearest
    }

    onPressed: function(event) {
      const nearest = findNearest(event.x, event.y)
      if (nearest < 0) { event.accepted = false; return }
      event.accepted = true
      root.point = nearest
    }
    onPositionChanged: function(event) {
      if (root.point >= 0) root.updatePoint(event.x, event.y)
      else root.hoveredPoint = findNearest(event.x, event.y)
    }
    onExited: root.hoveredPoint = -1
    onReleased: {
      const next = root.dragCurve
      root.cancelDrag()
      if (root.editable && next && next.some((value, i) => value !== root.curve[i]))
        root.changed(next)
    }
    onCanceled: root.cancelDrag()
  }
}
