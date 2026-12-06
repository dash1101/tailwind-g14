import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import QtQuick.Dialogs
import org.kde.kirigami as Kirigami
import TailwindBackend

// Keyboard RGB effect (tailwind-g14d SetAura). Changes apply immediately.
ColumnLayout {
    id: root
    Layout.fillWidth: true
    spacing: Kirigami.Units.smallSpacing

    readonly property var aura: Backend.aura && Backend.aura.mode ? Backend.aura
        : ({ mode: "static", colour: [255, 255, 255], colour2: [0, 0, 0], speed: "med", direction: "right" })
    readonly property bool usesColour: aura.mode === "static" || aura.mode === "breathe" || aura.mode === "pulse"
    readonly property bool animated: aura.mode !== "static"

    readonly property var swatches: ["#ffffff", "#ff0000", "#ff6a00", "#ffd000", "#00ff40", "#00e5ff", "#0050ff", "#8a2be2", "#ff2fb4"]

    function toHex(c) { return "#" + c.map(v => ("0" + v.toString(16)).slice(-2)).join("") }
    function toRgb(col) { return [Math.round(col.r * 255), Math.round(col.g * 255), Math.round(col.b * 255)] }
    function send(changes) {
        let e = JSON.parse(JSON.stringify(root.aura))
        for (const k in changes) e[k] = changes[k]
        Backend.setAura(e)
    }

    QQC2.Label { text: "Lighting"; opacity: 0.7; Layout.topMargin: Kirigami.Units.smallSpacing }
    Segmented {
        maxColumns: 5
        current: root.aura.mode
        options: [
            { value: "static", label: "Solid" },
            { value: "breathe", label: "Breathe" },
            { value: "pulse", label: "Pulse" },
            { value: "rainbow_cycle", label: "Cycle" },
            { value: "rainbow_wave", label: "Wave" }
        ]
        onPicked: value => root.send({ mode: value })
    }

    RowLayout {
        visible: root.usesColour
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label { text: root.aura.mode === "breathe" ? "Colours:" : "Colour:"; opacity: 0.7 }
        Repeater {
            model: root.swatches
            delegate: Rectangle {
                required property string modelData
                readonly property bool current: root.toHex(root.aura.colour) === modelData
                width: Kirigami.Units.gridUnit * 1.4
                height: width
                radius: width / 2
                color: modelData
                border.width: current ? 3 : 1
                border.color: current ? Kirigami.Theme.highlightColor : Qt.rgba(0.5, 0.5, 0.5, 0.6)
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.send({ colour: root.toRgb(parent.color) })
                }
            }
        }
        QQC2.ToolButton {
            icon.name: "color-picker"
            text: "Custom…"
            display: QQC2.AbstractButton.IconOnly
            QQC2.ToolTip.text: "Pick any colour"
            QQC2.ToolTip.visible: hovered
            onClicked: { picker.target = "colour"; picker.selectedColor = root.toHex(root.aura.colour); picker.open() }
        }
    }

    RowLayout {
        visible: root.aura.mode === "breathe"
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label { text: "Fades to:"; opacity: 0.7 }
        Rectangle {
            width: Kirigami.Units.gridUnit * 1.4
            height: width
            radius: width / 2
            color: root.toHex(root.aura.colour2 || [0, 0, 0])
            border.width: 1
            border.color: Qt.rgba(0.5, 0.5, 0.5, 0.6)
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: { picker.target = "colour2"; picker.selectedColor = parent.color; picker.open() }
            }
        }
        QQC2.Label { text: "(black = fade out)"; opacity: 0.5; font: Kirigami.Theme.smallFont }
    }

    RowLayout {
        visible: root.animated
        Layout.fillWidth: true
        QQC2.Label { text: "Speed:"; opacity: 0.7 }
        Segmented {
            current: root.aura.speed
            options: [{ value: "low", label: "Slow" }, { value: "med", label: "Medium" }, { value: "high", label: "Fast" }]
            onPicked: value => root.send({ speed: value })
        }
    }

    ColorDialog {
        id: picker
        property string target: "colour"
        title: "Keyboard colour"
        onAccepted: root.send({ [target]: root.toRgb(selectedColor) })
    }
}
