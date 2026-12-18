import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui

ColumnLayout {
  id: root

  property string label: ""
  property string hint: ""
  property string unit: ""
  property string applyLabel: ""
  property string currentPrefix: "Current: %1"
  property var limits: null
  property bool writable: true
  property bool allowUnchanged: false
  property bool stageOnly: false
  property bool hasCurrent: true
  property string unsetLabel: "Not set"
  property int keyboardStep: 1

  signal apply(int value)
  signal edited(int value)

  readonly property int lower: limits?.min ?? 0
  readonly property int upper: limits?.max ?? 0
  readonly property int current: Math.max(lower, Math.min(upper, limits?.current ?? lower))
  property var draft: null
  readonly property int selectedValue: draft === null ? current : Math.max(lower, Math.min(upper, draft))
  readonly property bool dirty: selectedValue !== current
  readonly property bool adjustable: writable && lower < upper

  visible: limits != null
  spacing: Style.spacing.sm

  function format(value) {
    return Commons.I18n.formatNumber(Number(value), 0) + (unit === "%" ? "%" : " " + unit)
  }

  function adjust(value) {
    const next = Math.max(lower, Math.min(upper, Math.round(value)))
    // In the mode editor the parent owns the draft, including unset values.
    draft = stageOnly ? null : next
    edited(next)
  }

  onCurrentChanged: draft = null

  RowLayout {
    Layout.fillWidth: true
    spacing: Style.spacing.lg

    ColumnLayout {
      Layout.fillWidth: true
      spacing: 0

      RowLayout {
        Layout.fillWidth: true
        spacing: Style.spacing.md

        Text {
          Layout.fillWidth: true
          Layout.minimumWidth: 0
          Layout.maximumWidth: Math.ceil(implicitWidth) + 1
          text: root.label
          textFormat: Text.PlainText
          elide: Text.ElideRight
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }

        InfoHint {
          Layout.minimumWidth: implicitWidth
          title: root.label
          hint: root.hint
        }

        Item { Layout.fillWidth: true; Layout.preferredWidth: 0 }
      }

      Text {
        Layout.fillWidth: true
        visible: root.hasCurrent && (root.dirty || slider.dragging)
        text: root.currentPrefix.arg(root.format(root.current))
        textFormat: Text.PlainText
        elide: Text.ElideRight
        color: Commons.Color.popups.text
        opacity: 0.72
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
      }
    }

    Rectangle {
      readonly property bool active: root.dirty || slider.dragging
      implicitWidth: valueLabel.implicitWidth + Style.space(12)
      implicitHeight: Style.space(24)
      radius: Style.cornerRadius
      color: active
        ? Qt.rgba(Commons.Color.accent.r, Commons.Color.accent.g, Commons.Color.accent.b, 0.2)
        : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.06)
      border.width: 1
      border.color: active
        ? Commons.Color.accent
        : Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.16)

      Text {
        id: valueLabel
        anchors.centerIn: parent
        width: Math.max(0, parent.width - Style.space(12))
        horizontalAlignment: Text.AlignHCenter
        elide: Text.ElideRight
        text: slider.dragging ? root.format(Math.round(slider.liveValue))
          : root.hasCurrent || root.draft !== null ? root.format(root.selectedValue) : root.unsetLabel
        textFormat: Text.PlainText
        color: parent.active ? Commons.Color.accent : Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
        font.bold: true
      }
    }
  }

  RowLayout {
    Layout.fillWidth: true
    spacing: Style.spacing.lg

    ColumnLayout {
      Layout.fillWidth: true
      spacing: 0

      PanelSlider {
        id: slider
        Layout.fillWidth: true
        minimum: root.lower
        maximum: root.upper
        value: root.selectedValue
        integer: true
        step: root.keyboardStep
        enabled: root.adjustable
        activeFocusOnTab: enabled
        Accessible.role: Accessible.Slider
        Accessible.name: root.label + " " + root.format(root.selectedValue)
        trackColor: activeFocus
          ? Style.focusFillFor(Commons.Color.popups.text, Commons.Color.accent)
          : Style.selectedFillFor(Commons.Color.popups.text, Commons.Color.accent)
        fillColor: enabled ? Commons.Color.accent : Qt.darker(Commons.Color.popups.text, 1.5)
        knobColor: activeFocus || enabled ? Commons.Color.accent : Qt.darker(Commons.Color.popups.text, 1.3)

        onReleased: next => root.adjust(next)
        Keys.onLeftPressed: root.adjust(root.selectedValue - root.keyboardStep)
        Keys.onRightPressed: root.adjust(root.selectedValue + root.keyboardStep)
        Keys.onPressed: function(event) {
          if (event.key === Qt.Key_Home) {
            root.adjust(root.lower)
            event.accepted = true
          } else if (event.key === Qt.Key_End) {
            root.adjust(root.upper)
            event.accepted = true
          }
        }
      }

      RowLayout {
        Layout.fillWidth: true

        Text {
          Layout.fillWidth: true
          text: root.format(root.lower)
          textFormat: Text.PlainText
          color: Commons.Color.popups.text
          opacity: 0.72
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }
        Text {
          text: root.format(root.upper)
          textFormat: Text.PlainText
          color: Commons.Color.popups.text
          opacity: 0.72
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
        }
      }
    }

    Button {
      visible: !root.stageOnly
      Layout.minimumWidth: Style.space(68)
      implicitHeight: Style.space(28)
      Layout.alignment: Qt.AlignVCenter
      text: root.applyLabel
      fontSize: Style.font.bodySmall
      focusable: true
      bordered: true
      enabled: root.writable && (root.dirty || root.allowUnchanged) && !slider.dragging
      selected: root.dirty
      opacity: enabled ? 1 : 0.55
      onClicked: root.apply(root.selectedValue)
    }
  }
}
