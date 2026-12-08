import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Visually distinct settings block with a themed surface, left accent bar,
// crisp border, optional header controls, and Victoria-style hover tooltip.
Rectangle {
  id: root
  property string title: ""
  property string hint: ""
  property color accentColor: Commons.Color.accent
  default property alias body: bodyColumn.data
  property alias headerRight: rightSlot.data

  width: parent ? parent.width : Style.space(420)
  implicitHeight: outerColumn.implicitHeight + Style.spacing.md * 2
  radius: Style.cornerRadius
  color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.055)
  border.width: 1
  border.color: titleMouse.containsMouse && root.hint !== ""
    ? root.accentColor
    : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

  Behavior on border.color { ColorAnimation { duration: Style.duration(120) } }

  Column {
    id: outerColumn
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.margins: Style.spacing.md
    spacing: Style.spacing.sm

    RowLayout {
      id: headerRow
      width: parent.width
      visible: root.title !== "" || rightSlot.children.length > 0
      spacing: Style.spacing.xs

      Item {
        Layout.fillWidth: true
        implicitHeight: Math.max(titleRow.implicitHeight, Style.space(22))

        Row {
          id: titleRow
          anchors.verticalCenter: parent.verticalCenter
          spacing: Style.spacing.xs

          Rectangle {
            visible: root.title !== ""
            width: Style.space(3)
            height: Style.space(13)
            radius: Style.space(2)
            anchors.verticalCenter: parent.verticalCenter
            color: root.accentColor
            opacity: 0.85
          }

          Text {
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: root.title
            color: Commons.Color.popups.text
            opacity: 0.92
            font.family: Style.font.family
            font.pixelSize: Style.font.bodySmall
            font.bold: true
          }

          InfoHint {
            anchors.verticalCenter: parent.verticalCenter
            title: root.title
            hint: root.hint
          }
        }

        MouseArea {
          id: titleMouse
          anchors.fill: titleRow
          hoverEnabled: root.hint !== ""
          acceptedButtons: Qt.NoButton
          cursorShape: root.hint !== "" ? Qt.WhatsThisCursor : Qt.ArrowCursor
        }

        PanelToolTip {
          visible: titleMouse.containsMouse && root.hint !== ""
          delay: 250
          timeout: 20000
          width: Style.space(320)
          text: (root.title !== "" ? root.title + "\n\n" : "") + root.hint
        }
      }

      Row {
        id: rightSlot
        spacing: Style.spacing.xs
        Layout.alignment: Qt.AlignVCenter
      }
    }

    Column {
      id: bodyColumn
      width: parent.width
      visible: children.length > 0
      spacing: Style.spacing.sm
    }
  }
}
