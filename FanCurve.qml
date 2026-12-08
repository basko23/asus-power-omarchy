import QtQuick
import qs.Commons
import qs.Commons as Commons

// 8-point temperature/duty curve editor. Curves are staged until Apply.
Item {
  id: root
  property string title: ""
  property var curve: null
  property var safety: ({})
  property color lineColor: Commons.Color.accent
  signal changed(var curve)

  readonly property real marginLeft: Style.space(42)
  readonly property real marginRight: Style.space(16)
  readonly property real marginTop: Style.space(30)
  readonly property real marginBottom: Style.space(28)
  readonly property real plotWidth: Math.max(1, width - marginLeft - marginRight)
  readonly property real plotHeight: Math.max(1, height - marginTop - marginBottom)
  readonly property int firstTemp: safety.fan_temp_min ?? 20
  readonly property int lastTemp: safety.fan_full_temp ?? 95
  property int point: -1
  property int hoveredPoint: -1
  property var dragCurve: null

  implicitHeight: Style.space(192)
  visible: !!(curve && curve.length === 16)

  function xFor(value) {
    return marginLeft + (value - firstTemp) * plotWidth / (lastTemp - firstTemp)
  }
  function yFor(value) {
    return marginTop + (100 - value) * plotHeight / 100
  }
  function floorFor(index, temperature) {
    if (index === 7) return 100
    return Math.min(100, (safety.fan_min_duty ?? 20)
      + 2 * Math.max(0, temperature - (safety.fan_ramp_start ?? 55)))
  }
  function updatePoint(x, y) {
    const points = root.dragCurve.slice()
    const temp = Math.round(root.firstTemp + (x - root.marginLeft) * (root.lastTemp - root.firstTemp) / root.plotWidth)
    const duty = Math.round(100 - (y - root.marginTop) * 100 / root.plotHeight)
    const minTemp = point === 0 ? root.firstTemp : points[point - 1]
    const maxTemp = point === 7 ? root.lastTemp : points[point + 1]
    points[point] = Math.max(minTemp, Math.min(maxTemp, temp))
    const lower = Math.max(root.floorFor(point, points[point]), point === 0 ? 0 : points[point + 7])
    const upper = point === 7 ? 100 : points[point + 9]
    points[point + 8] = Math.max(lower, Math.min(upper, duty))
    for (let i = point + 1; i < 8; ++i) points[i + 8] = Math.max(points[i + 8], points[i + 7])
    root.dragCurve = points
  }

  onCurveChanged: graph.requestPaint()
  onDragCurveChanged: graph.requestPaint()
  onLineColorChanged: graph.requestPaint()
  onPointChanged: graph.requestPaint()
  onHoveredPointChanged: graph.requestPaint()
  onWidthChanged: graph.requestPaint()
  onHeightChanged: graph.requestPaint()
  onEnabledChanged: graph.requestPaint()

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
    opacity: root.enabled ? 0.55 : 0.35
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
      ctx.fillText(root.title, Style.space(10), Style.space(18))

      ctx.font = Style.font.bodySmall + "px " + Style.font.family
      ctx.strokeStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.16)
      ctx.lineWidth = 1
      ctx.textAlign = "right"
      for (let duty = 0; duty <= 100; duty += 25) {
        const y = root.yFor(duty)
        ctx.beginPath()
        ctx.moveTo(root.marginLeft, y)
        ctx.lineTo(root.width - root.marginRight, y)
        ctx.stroke()
        ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.72)
        ctx.fillText(duty + "%", root.marginLeft - Style.space(6), y + Style.space(4))
      }
      ctx.textAlign = "center"
      for (const temp of [30, 50, 70, 90]) {
        const x = root.xFor(temp)
        ctx.beginPath()
        ctx.moveTo(x, root.marginTop)
        ctx.lineTo(x, root.yFor(0))
        ctx.stroke()
        ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.72)
        ctx.fillText(temp + "°", x, root.yFor(0) + Style.space(16))
      }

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
      ctx.fillStyle = Qt.rgba(root.lineColor.r, root.lineColor.g, root.lineColor.b, root.enabled ? 0.14 : 0.08)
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
        ctx.fillStyle = root.lineColor
        ctx.textAlign = "right"
        ctx.font = "bold " + Style.font.bodySmall + "px " + Style.font.family
        ctx.fillText(readout, root.width - Style.space(10), Style.space(18))

        // Floating callout pill right above the hovered/dragged point
        const px = root.xFor(points[activeIdx])
        const py = root.yFor(points[activeIdx + 8])
        ctx.font = "bold " + Style.font.caption + "px " + Style.font.family
        const tw = ctx.measureText(readout).width
        const bw = tw + Style.space(12)
        const bh = Style.space(20)
        const bx = Math.max(root.marginLeft, Math.min(root.width - root.marginRight - bw, px - bw / 2))
        const by = py - bh - Style.space(10) < root.marginTop ? py + Style.space(10) : py - bh - Style.space(10)
        ctx.fillStyle = Commons.Color.tooltip.background
        ctx.strokeStyle = root.lineColor
        ctx.lineWidth = 1.2
        ctx.beginPath()
        ctx.roundedRect(bx, by, bw, bh, 4, 4)
        ctx.fill()
        ctx.stroke()
        ctx.fillStyle = Commons.Color.tooltip.text
        ctx.textAlign = "center"
        ctx.fillText(readout, bx + bw / 2, by + bh * 0.68)
      }
    }
  }

  MouseArea {
    anchors.fill: parent
    hoverEnabled: true
    enabled: root.enabled && root.visible
    cursorShape: root.point >= 0 ? Qt.ClosedHandCursor
      : root.hoveredPoint >= 0 ? Qt.OpenHandCursor : Qt.ArrowCursor

    function findNearest(x, y) {
      if (!root.curve || root.curve.length !== 16) return -1
      let nearest = -1
      let distance = Style.space(20)
      for (let i = 0; i < 8; ++i) {
        const d = Math.hypot(x - root.xFor(root.curve[i]), y - root.yFor(root.curve[i + 8]))
        if (d <= distance) { nearest = i; distance = d }
      }
      return nearest
    }

    onPressed: function(event) {
      const nearest = findNearest(event.x, event.y)
      if (nearest < 0) { event.accepted = false; return }
      root.point = nearest
      root.dragCurve = root.curve.slice()
    }
    onPositionChanged: function(event) {
      if (root.point >= 0) root.updatePoint(event.x, event.y)
      else root.hoveredPoint = findNearest(event.x, event.y)
    }
    onExited: root.hoveredPoint = -1
    onReleased: {
      if (root.dragCurve !== null) root.changed(root.dragCurve)
      root.dragCurve = null
      root.point = -1
    }
    onCanceled: {
      root.dragCurve = null
      root.point = -1
    }
  }
}
