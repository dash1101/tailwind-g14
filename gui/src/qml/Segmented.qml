import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2

// Exclusive buttons, wrapping into rows when there are many. options: [{ value, label, icon? }]
GridLayout {
    id: seg
    property int maxColumns: 4
    columns: Math.max(1, Math.min(options.length, maxColumns))
    columnSpacing: 2
    rowSpacing: 2
    property var options: []
    property var current
    signal picked(var value)

    Layout.fillWidth: true

    Repeater {
        model: seg.options
        delegate: QQC2.Button {
            required property var modelData
            Layout.fillWidth: true
            Layout.preferredWidth: 1 // equal widths
            text: modelData.label
            icon.name: modelData.icon || ""
            checkable: true
            checked: modelData.value === seg.current
            onClicked: {
                // keep the checked state driven by `current`, not by the click
                checked = Qt.binding(() => modelData.value === seg.current)
                if (modelData.value !== seg.current)
                    seg.picked(modelData.value)
            }
        }
    }
}
