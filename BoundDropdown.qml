import QtQuick
import qs.Ui

// Dropdown assigns value directly when an option is picked. Restore the
// binding so that Discard, mode switches and failed commands update the label.
Dropdown {
  id: control
  required property string modelValue
  value: modelValue
  onChanged: control.value = Qt.binding(() => control.modelValue)
}
