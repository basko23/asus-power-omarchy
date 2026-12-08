import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Visually distinct settings block with a unified icon+accent mini-badge
// for exact vertical grid alignment across every card.
Rectangle {
  id: root
  property string title: ""
  property string icon: ""
  property string hint: ""
  property color accentColor: Commons.Color.accent
  default property alias body: bodyColumn.data
  property alias headerRight: rightSlot.data

  width: parent ? parent.width : Style.space(420)
  implicitHeight: outerColumn.implicitHeight + Style.spacing.lg * 2
  radius: Style.cornerRadius
  color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.055)
  border.width: 1
  border.color: titleMouse.containsMouse && root.hint !== ""
    ? root.accentColor
    : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

  Behavior on border.color { ColorAnimation { duration: Style.duration(120) } }

  function findHost() {
    let p = root.parent
    while (p) {
      if (typeof p.setHint === "function") return p
      p = p.parent
    }
    return null
  }

  Column {
    id: outerColumn
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.margins: Style.spacing.lg
    spacing: Style.spacing.md

    RowLayout {
      id: headerRow
      width: parent.width
      visible: root.title !== "" || rightSlot.children.length > 0
      spacing: Style.spacing.sm

      Item {
        Layout.fillWidth: true
        implicitHeight: Math.max(titleRow.implicitHeight, Style.space(24))

        Row {
          id: titleRow
          anchors.verticalCenter: parent.verticalCenter
          spacing: Style.space(10)

          // Unified accent-bar + icon mini-block with fixed width so all titles align on one vertical axis
          Rectangle {
            visible: root.icon !== "" || root.title !== ""
            width: root.icon !== "" ? Style.space(26) : Style.space(4)
            height: Style.space(22)
            radius: Math.max(2, Style.cornerRadius > 0 ? Math.min(Style.cornerRadius, 5) : 0)
            anchors.verticalCenter: parent.verticalCenter
            color: Qt.rgba(root.accentColor.r, root.accentColor.g, root.accentColor.b, 0.14)
            border.width: 1
            border.color: Qt.rgba(root.accentColor.r, root.accentColor.g, root.accentColor.b, 0.32)
            clip: true

            Rectangle {
              anchors.left: parent.left
              anchors.top: parent.top
              anchors.bottom: parent.bottom
              width: Style.space(3)
              color: root.accentColor
            }

            Text {
              visible: root.icon !== ""
              anchors.centerIn: parent
              anchors.horizontalCenterOffset: Style.space(1)
              textFormat: Text.PlainText
              text: root.icon
              color: root.accentColor
              font.family: Style.font.family
              font.pixelSize: Style.font.bodySmall
            }
          }

          Row {
            anchors.verticalCenter: parent.verticalCenter
            spacing: Style.space(6)

            Text {
              anchors.verticalCenter: parent.verticalCenter
              textFormat: Text.PlainText
              text: root.title
              color: Commons.Color.popups.text
              opacity: 0.94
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
        }

        MouseArea {
          id: titleMouse
          anchors.fill: titleRow
          hoverEnabled: root.hint !== ""
          acceptedButtons: Qt.NoButton
          cursorShape: root.hint !== "" ? Qt.WhatsThisCursor : Qt.ArrowCursor
          onEntered: {
            const host = root.findHost()
            if (host && root.hint !== "") host.setHint(root.title, root.hint, root)
          }
          onExited: {
            const host = root.findHost()
            if (host) host.clearHint(root)
          }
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

  Component.onDestruction: {
    const host = root.findHost()
    if (host) host.clearHint(root)
  }
}
