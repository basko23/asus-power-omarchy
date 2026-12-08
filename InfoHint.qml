import QtQuick
import qs.Commons
import qs.Commons as Commons

// Compact info icon that feeds the panel's docked Victoria-style inspector card.
Item {
  id: root
  property string hint: ""
  property string title: ""

  visible: hint !== ""
  implicitWidth: Style.space(16)
  implicitHeight: Style.space(16)

  function findHost() {
    let p = root.parent
    while (p) {
      if (typeof p.setHint === "function") return p
      p = p.parent
    }
    return null
  }

  Rectangle {
    anchors.fill: parent
    radius: width / 2
    color: mouse.containsMouse
      ? Style.selectedFillFor(Commons.Color.popups.text, Commons.Color.accent)
      : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.08)
    border.width: 1
    border.color: mouse.containsMouse
      ? Commons.Color.accent
      : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.22)

    Text {
      anchors.centerIn: parent
      text: "?"
      textFormat: Text.PlainText
      color: mouse.containsMouse ? Commons.Color.accent : Commons.Color.popups.text
      opacity: mouse.containsMouse ? 1.0 : 0.72
      font.family: Style.font.family
      font.pixelSize: Style.font.caption
      font.bold: true
    }
  }

  MouseArea {
    id: mouse
    anchors.fill: parent
    hoverEnabled: true
    acceptedButtons: Qt.NoButton
    cursorShape: Qt.WhatsThisCursor
    onEntered: {
      const host = root.findHost()
      if (host && root.hint !== "") host.setHint(root.title, root.hint, root)
    }
    onExited: {
      const host = root.findHost()
      if (host) host.clearHint(root)
    }
  }

  Component.onDestruction: {
    const host = root.findHost()
    if (host) host.clearHint(root)
  }
}
