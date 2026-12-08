import QtQuick
import qs.Commons
import qs.Commons as Commons

// ASUS Power's 8-point temperature/duty editor. Curves are staged until Apply.
Item {
  id: root
  property string title: ""
  property var curve: null
  property var safety: ({})
  property color lineColor: Commons.Color.accent
  signal changed(var curve)

  readonly property real marginLeft: Style.space(42)
  readonly property real marginRight: Style.space(18)
  readonly property real marginTop: Style.space(28)
  readonly property real marginBottom: Style.space(28)
  readonly property real plotWidth: Math.max(1, width - marginLeft - marginRight)
  readonly property real plotHeight: height - marginTop - marginBottom
  readonly property int firstTemp: safety.fan_temp_min ?? 20
  readonly property int lastTemp: safety.fan_full_temp ?? 95
  property int point: -1
  property var dragCurve: null

  implicitHeight: Style.space(184)
  visible: curve && curve.length === 16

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
  Connections {
    target: Commons.Color
    function onForegroundChanged() { graph.requestPaint() }
  }

  Canvas {
    id: graph
    anchors.fill: parent
    onPaint: {
      const ctx = getContext("2d")
      ctx.reset()
      ctx.font = Style.font.bodySmall + "px " + Style.font.family
      ctx.fillStyle = Commons.Color.popups.text
      ctx.fillText(root.title, 0, Style.space(14))
      ctx.strokeStyle = Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.18)
      ctx.textAlign = "right"
      for (let duty = 0; duty <= 100; duty += 25) {
        const y = root.yFor(duty)
        ctx.beginPath()
        ctx.moveTo(root.marginLeft, y)
        ctx.lineTo(root.width - root.marginRight, y)
        ctx.stroke()
        ctx.fillText(duty + "%", root.marginLeft - Style.space(5), y + Style.space(4))
      }
      ctx.textAlign = "center"
      for (const temp of [30, 50, 70, 90]) {
        const x = root.xFor(temp)
        ctx.beginPath()
        ctx.moveTo(x, root.marginTop)
        ctx.lineTo(x, root.yFor(0))
        ctx.stroke()
        ctx.fillText(temp + "°", x, root.yFor(0) + Style.space(17))
      }
      const points = root.dragCurve ?? root.curve
      if (!points || points.length !== 16) return
      ctx.strokeStyle = root.lineColor
      ctx.lineWidth = Style.space(2)
      ctx.beginPath()
      for (let i = 0; i < 8; ++i) {
        const x = root.xFor(points[i]), y = root.yFor(points[i + 8])
        if (i === 0) ctx.moveTo(x, y)
        else ctx.lineTo(x, y)
      }
      ctx.stroke()
      for (let i = 0; i < 8; ++i) {
        ctx.fillStyle = i === root.point ? Commons.Color.popups.text : root.lineColor
        ctx.beginPath()
        ctx.arc(root.xFor(points[i]), root.yFor(points[i + 8]), Style.space(4), 0, Math.PI * 2)
        ctx.fill()
      }
      if (root.point >= 0) {
        ctx.fillStyle = Commons.Color.popups.text
        ctx.textAlign = "right"
        ctx.fillText(points[root.point] + " °C / " + points[root.point + 8] + "%", root.width - root.marginRight, Style.space(14))
      }
    }
  }

  MouseArea {
    anchors.fill: parent
    hoverEnabled: true
    enabled: root.enabled && root.visible
    cursorShape: root.point < 0 ? Qt.ArrowCursor : Qt.ClosedHandCursor

    onPressed: function(event) {
      let nearest = -1
      let distance = Style.space(20)
      for (let i = 0; i < 8; ++i) {
        const d = Math.hypot(event.x - root.xFor(root.curve[i]), event.y - root.yFor(root.curve[i + 8]))
        if (d <= distance) { nearest = i; distance = d }
      }
      if (nearest < 0) { event.accepted = false; return }
      root.point = nearest
      root.dragCurve = root.curve.slice()
    }
    onPositionChanged: event => { if (root.point >= 0) root.updatePoint(event.x, event.y) }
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
