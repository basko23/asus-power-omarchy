import QtQuick
import qs.Commons
import qs.Commons as Commons

// Crisp, minimalist vector laptop illustration following the active Omarchy theme.
Item {
  id: root
  property bool gpuActive: false
  property bool onAc: true

  implicitWidth: Style.space(48)
  implicitHeight: Style.space(36)

  onGpuActiveChanged: canvas.requestPaint()
  onOnAcChanged: canvas.requestPaint()
  onWidthChanged: canvas.requestPaint()
  onHeightChanged: canvas.requestPaint()

  Connections {
    target: Commons.Color
    function onForegroundChanged() { canvas.requestPaint() }
    function onBackgroundChanged() { canvas.requestPaint() }
    function onAccentChanged() { canvas.requestPaint() }
    function onWarningChanged() { canvas.requestPaint() }
    function onMutedChanged() { canvas.requestPaint() }
  }

  Canvas {
    id: canvas
    anchors.fill: parent
    onPaint: {
      const ctx = getContext("2d")
      ctx.reset()
      const w = width
      const h = height
      const fg = Commons.Color.popups.text
      const accent = root.gpuActive ? Commons.Color.warning : Commons.Color.accent
      const r = Style.cornerRadius > 0 ? 3 : 0

      function roundRect(x, y, rw, rh, tl, tr, br, bl) {
        ctx.beginPath()
        ctx.moveTo(x + tl, y)
        ctx.lineTo(x + rw - tr, y)
        ctx.quadraticCurveTo(x + rw, y, x + rw, y + tr)
        ctx.lineTo(x + rw, y + rh - br)
        ctx.quadraticCurveTo(x + rw, y + rh, x + rw - br, y + rh)
        ctx.lineTo(x + bl, y + rh)
        ctx.quadraticCurveTo(x, y + rh, x, y + rh - bl)
        ctx.lineTo(x, y + tl)
        ctx.quadraticCurveTo(x, y, x + tl, y)
        ctx.closePath()
      }

      // Outer display lid
      const lidX = Math.round(w * 0.13) + 0.5
      const lidY = Math.round(h * 0.10) + 0.5
      const lidW = Math.round(w * 0.74)
      const lidH = Math.round(h * 0.58)

      roundRect(lidX, lidY, lidW, lidH, r, r, 1, 1)
      ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.08)
      ctx.fill()
      ctx.lineWidth = 1.6
      ctx.strokeStyle = fg
      ctx.stroke()

      // Inner active screen surface
      const pad = 3
      const sx = lidX + pad
      const sy = lidY + pad
      const sw = lidW - pad * 2
      const sh = lidH - pad * 2
      const grad = ctx.createLinearGradient(sx, sy, sx + sw, sy + sh)
      grad.addColorStop(0, Qt.rgba(accent.r, accent.g, accent.b, 0.24))
      grad.addColorStop(1, Qt.rgba(accent.r, accent.g, accent.b, 0.05))
      roundRect(sx, sy, sw, sh, Math.max(0, r - 1), Math.max(0, r - 1), 0, 0)
      ctx.fillStyle = grad
      ctx.fill()

      // Minimalist waveform / performance curve inside screen
      ctx.strokeStyle = accent
      ctx.lineWidth = 1.8
      ctx.lineCap = "round"
      ctx.lineJoin = "round"
      ctx.beginPath()
      ctx.moveTo(sx + sw * 0.14, sy + sh * 0.74)
      ctx.lineTo(sx + sw * 0.38, sy + sh * 0.56)
      ctx.lineTo(sx + sw * 0.62, sy + sh * 0.42)
      ctx.lineTo(sx + sw * 0.86, sy + sh * 0.22)
      ctx.stroke()

      // Live status dot on curve tip
      ctx.fillStyle = accent
      ctx.beginPath()
      ctx.arc(sx + sw * 0.86, sy + sh * 0.22, 2.0, 0, Math.PI * 2)
      ctx.fill()

      // Sleek base deck with centered thumb-notch
      const baseX = Math.round(w * 0.04) + 0.5
      const baseY = lidY + lidH + 2
      const baseW = Math.round(w * 0.92)
      const baseH = Math.round(h * 0.15)
      roundRect(baseX, baseY, baseW, baseH, 1, 1, r + 1, r + 1)
      ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.14)
      ctx.fill()
      ctx.lineWidth = 1.5
      ctx.strokeStyle = fg
      ctx.stroke()

      // Centered thumb-notch highlight
      ctx.strokeStyle = accent
      ctx.lineWidth = 1.6
      ctx.beginPath()
      ctx.moveTo(w * 0.40, baseY + baseH * 0.5)
      ctx.lineTo(w * 0.60, baseY + baseH * 0.5)
      ctx.stroke()
    }
  }
}
