import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Compact info icon with a detailed, wrapped Victoria-style hover tooltip.
Item {
  id: root
  property string hint: ""
  property string title: ""
  property real maxWidth: Style.space(320)

  visible: hint !== ""
  implicitWidth: Style.space(18)
  implicitHeight: Style.space(18)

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
  }

  PanelToolTip {
    visible: mouse.containsMouse && root.hint !== ""
    delay: 250
    timeout: 20000
    width: root.maxWidth
    text: (root.title !== "" ? root.title + "\n\n" : "") + root.hint
  }
}
