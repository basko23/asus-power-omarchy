import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "ModeUi.js" as ModeUi

GridLayout {
  id: grid
  required property var modes
  required property var strings
  required property int activeId
  required property int selectedId
  property bool iconsOnly: false
  property bool builtinOnly: false
  signal chosen(var mode)
  signal showHint(string title, string body, Item owner)
  signal hideHint(Item owner)

  readonly property int minCell: Style.space(iconsOnly ? 46 : 132)
  columns: ModeUi.columns(modes.length, Math.floor((width + columnSpacing) / (minCell + columnSpacing)), iconsOnly)
  columnSpacing: Style.spacing.md
  rowSpacing: Style.spacing.md
  uniformCellWidths: true

  Repeater {
    model: grid.modes
    delegate: Button {
      id: cell
      required property var modelData
      readonly property bool running: modelData.id === grid.activeId
      Layout.fillWidth: true
      Layout.preferredWidth: 1
      implicitHeight: Math.max(Style.space(32), Style.font.icon + Style.spacing.xxl)
      selected: modelData.id === grid.selectedId
      enabled: !grid.builtinOnly || modelData.builtin
      foreground: Commons.Color.popups.text
      opacity: enabled ? 1 : 0.6
      bordered: true
      focusable: true
      Accessible.role: Accessible.Button
      Accessible.name: modelData.name
      onClicked: grid.chosen(modelData)
      onHovered: hovered => {
        if (hovered) grid.showHint(modelData.name, ModeUi.hint(grid.strings, modelData), cell)
        else grid.hideHint(cell)
      }

      Rectangle {
        visible: cell.running
        anchors.fill: parent
        radius: Style.cornerRadius
        color: Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.12)
        border.width: 1
        border.color: Commons.Color.accent
      }

      OpticalGlyph {
        id: glyph
        anchors.verticalCenter: parent.verticalCenter
        anchors.left: parent.left
        anchors.leftMargin: grid.iconsOnly ? Math.round((parent.width - width) / 2) : Style.spacing.lg
        width: Style.space(18)
        height: width
        text: ModeUi.icon(cell.modelData)
        fontSize: Style.font.icon
        paintedSize: Style.space(grid.iconsOnly ? 16 : 13)
        color: cell.running ? Commons.Color.accent : cell.foreground
      }

      Text {
        visible: !grid.iconsOnly
        anchors.left: glyph.right
        anchors.leftMargin: Style.spacing.md
        anchors.right: parent.right
        anchors.rightMargin: cell.running ? indicator.width + Style.spacing.lg * 2 : Style.spacing.lg
        anchors.verticalCenter: parent.verticalCenter
        textFormat: Text.PlainText
        text: cell.modelData.name
        elide: Text.ElideRight
        color: cell.foreground
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
        font.bold: cell.selected
      }

      Rectangle {
        id: indicator
        visible: cell.running
        anchors.right: parent.right
        anchors.rightMargin: grid.iconsOnly ? Style.spacing.sm : Style.spacing.lg
        y: grid.iconsOnly ? Style.spacing.sm : Math.round((parent.height - height) / 2)
        width: Style.space(grid.iconsOnly ? 5 : 6)
        height: width
        radius: width / 2
        color: Commons.Color.accent
      }
    }
  }
}
