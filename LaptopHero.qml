import QtQuick
import qs.Commons
import qs.Commons as Commons

// Custom vector ASUS ROG laptop illustration that follows the active Omarchy theme live.
Item {
  id: root
  property bool gpuActive: false
  property bool onAc: true

  implicitWidth: Style.space(44)
  implicitHeight: Style.space(34)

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

      // Lid / screen outer frame
      const lidX = w * 0.14
      const lidY = h * 0.08
      const lidW = w * 0.72
      const lidH = h * 0.58
      const r = Math.max(2, Math.min(4, Style.cornerRadius > 0 ? 3 : 0))

      function roundRect(x, y, rw, rh, rad) {
        ctx.beginPath()
        ctx.moveTo(x + rad, y)
        ctx.lineTo(x + rw - rad, y)
        ctx.quadraticCurveTo(x + rw, y, x + rw, y + rad)
        ctx.lineTo(x + rw, y + rh - rad)
        ctx.quadraticCurveTo(x + rw, y + rh, x + rw - rad, y + rh)
        ctx.lineTo(x + rad, y + rh)
        ctx.quadraticCurveTo(x, y + rh, x, y + rh - rad)
        ctx.lineTo(x, y + rad)
        ctx.quadraticCurveTo(x, y, x + rad, y)
        ctx.closePath()
      }

      // Subtle screen glow fill
      roundRect(lidX, lidY, lidW, lidH, r)
      ctx.fillStyle = Qt.rgba(accent.r, accent.g, accent.b, 0.14)
      ctx.fill()
      ctx.lineWidth = 1.6
      ctx.strokeStyle = fg
      ctx.stroke()

      // Diagonal ROG Zephyrus-inspired accent slash inside screen
      ctx.save()
      roundRect(lidX + 2, lidY + 2, lidW - 4, lidH - 4, Math.max(0, r - 1))
      ctx.clip()
      ctx.strokeStyle = accent
      ctx.lineWidth = 2.0
      ctx.beginPath()
      ctx.moveTo(lidX + lidW * 0.18, lidY + lidH * 0.85)
      ctx.lineTo(lidX + lidW * 0.55, lidY + lidH * 0.18)
      ctx.stroke()

      ctx.strokeStyle = Qt.rgba(accent.r, accent.g, accent.b, 0.45)
      ctx.lineWidth = 1.2
      ctx.beginPath()
      ctx.moveTo(lidX + lidW * 0.36, lidY + lidH * 0.85)
      ctx.lineTo(lidX + lidW * 0.73, lidY + lidH * 0.18)
      ctx.stroke()
      ctx.restore()

      // Status LED dot in top-right of screen
      ctx.fillStyle = accent
      ctx.beginPath()
      ctx.arc(lidX + lidW - 5, lidY + 5, 1.8, 0, Math.PI * 2)
      ctx.fill()

      // Base / deck trapezoid
      const baseTopY = lidY + lidH + 2
      const baseBotY = h * 0.90
      ctx.beginPath()
      ctx.moveTo(lidX - 2, baseTopY)
      ctx.lineTo(lidX + lidW + 2, baseTopY)
      ctx.lineTo(w * 0.95, baseBotY)
      ctx.lineTo(w * 0.05, baseBotY)
      ctx.closePath()
      ctx.fillStyle = Qt.rgba(fg.r, fg.g, fg.b, 0.12)
      ctx.fill()
      ctx.lineWidth = 1.5
      ctx.strokeStyle = fg
      ctx.stroke()

      // Accent keyboard/touchpad highlight line on base
      ctx.strokeStyle = accent
      ctx.lineWidth = 1.5
      ctx.beginPath()
      ctx.moveTo(w * 0.36, (baseTopY + baseBotY) * 0.55)
      ctx.lineTo(w * 0.64, (baseTopY + baseBotY) * 0.55)
      ctx.stroke()
    }
  }
}
