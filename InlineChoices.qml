import QtQuick
import qs.Commons
import qs.Ui

Flow {
  id: root

  property var options: []
  property string value: ""
  signal chosen(string value)

  spacing: Style.spacing.sm

  Repeater {
    model: root.options
    delegate: Button {
      required property var modelData
      text: modelData.label
      selected: String(modelData.value) === root.value
      enabled: modelData.enabled !== false
      focusable: true
      bordered: true
      onClicked: root.chosen(String(modelData.value))
    }
  }
}
