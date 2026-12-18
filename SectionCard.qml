import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Keep a fixed icon column and let long headings wrap before the controls.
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
  border.color: titleMouse.hovered && root.hint !== ""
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

    GridLayout {
      width: parent.width
      visible: root.title !== "" || rightSlot.children.length > 0
      columns: titleRow.implicitWidth + columnSpacing + rightSlot.implicitWidth > width ? 1 : 2
      columnSpacing: Style.spacing.lg
      rowSpacing: Style.spacing.md

      RowLayout {
        id: titleRow
        Layout.fillWidth: true
        Layout.minimumHeight: Style.space(24)
        spacing: Style.spacing.md

        Rectangle {
          visible: root.icon !== ""
          implicitWidth: Style.space(22)
          implicitHeight: implicitWidth
          radius: Style.cornerRadius
          color: Qt.rgba(root.accentColor.r, root.accentColor.g, root.accentColor.b, 0.14)

          OpticalGlyph {
            anchors.fill: parent
            text: root.icon
            color: root.accentColor
            fontSize: Style.font.icon
            paintedSize: Style.space(13)
          }
        }

        Text {
          Layout.fillWidth: true
          Layout.minimumWidth: 0
          Layout.maximumWidth: Math.ceil(implicitWidth) + 1
          textFormat: Text.PlainText
          text: root.title
          wrapMode: Text.Wrap
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
          font.bold: true
        }

        InfoHint {
          title: root.title
          hint: root.hint
        }

        Item { Layout.fillWidth: true }

        HoverHandler {
          id: titleMouse
          enabled: root.hint !== ""
          cursorShape: Qt.WhatsThisCursor
          onHoveredChanged: {
            const host = root.findHost()
            if (!host) return
            if (hovered) host.setHint(root.title, root.hint, root)
            else host.clearHint(root)
          }
        }
      }

      Row {
        id: rightSlot
        spacing: Style.spacing.sm
        Layout.alignment: Qt.AlignRight | Qt.AlignVCenter
      }
    }

    Column {
      id: bodyColumn
      width: parent.width
      spacing: Style.spacing.md
    }
  }

  Component.onDestruction: {
    const host = root.findHost()
    if (host) host.clearHint(root)
  }
}
