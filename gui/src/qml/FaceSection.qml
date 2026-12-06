import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

// Face unlock (Howdy + IR camera). Every change asks for admin authentication, so no
// program can quietly enrol another face.
Section {
    id: sec
    title: "Face unlock"
    readonly property var f: Backend.face || ({})
    visible: f.installed === true
    subtitle: "Unlock with the IR camera, like Windows Hello. Your password always works too, and is still needed to log in after a restart. Changes here ask for your password."

    QQC2.Switch {
        text: "Face unlock on"
        checked: sec.f.enabled === true
        onToggled: Backend.setFaceOptions(checked, sec.f.certainty || 3.5, sec.f.save_failed === true)
    }
    ColumnLayout {
        enabled: sec.f.enabled === true
        Layout.leftMargin: Kirigami.Units.gridUnit
        spacing: 0
        QQC2.CheckBox {
            text: "Lock screen" + (sec.f.lock_available ? "" : " (KDE Plasma only)")
            enabled: sec.f.lock_available === true
            checked: sec.f.lock === true
            onToggled: Backend.setFacePlace("lock", checked)
        }
        QQC2.CheckBox {
            text: "Admin prompts (installing, system settings)"
            checked: sec.f.polkit === true
            onToggled: Backend.setFacePlace("polkit", checked)
        }
        QQC2.CheckBox {
            text: "sudo in terminals"
            checked: sec.f.sudo === true
            onToggled: Backend.setFacePlace("sudo", checked)
        }
    }

    RowLayout {
        Layout.fillWidth: true
        enabled: sec.f.enabled === true
        QQC2.Label { text: "Strictness:"; opacity: 0.7 }
        QQC2.Label { text: "Stricter"; font: Kirigami.Theme.smallFont; opacity: 0.6 }
        QQC2.Slider {
            id: strict
            Layout.fillWidth: true
            from: 2.5; to: 4.5; stepSize: 0.1
            snapMode: QQC2.Slider.SnapAlways
            value: sec.f.certainty || 3.5
            onPressedChanged: if (!pressed && Math.abs(value - (sec.f.certainty || 3.5)) > 0.01)
                Backend.setFaceOptions(true, Math.round(value * 10) / 10, sec.f.save_failed === true)
        }
        QQC2.Label { text: "Easier"; font: Kirigami.Theme.smallFont; opacity: 0.6 }
        QQC2.Label { text: strict.value.toFixed(1); Layout.minimumWidth: Kirigami.Units.gridUnit * 1.5 }
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: "Lower means a face has to match yours more closely. If it starts missing you, add another face below (glasses, dark room, different angle) before making it easier."
    }

    QQC2.Label { text: "Your faces"; opacity: 0.7; Layout.topMargin: Kirigami.Units.smallSpacing }
    Repeater {
        model: sec.f.models || []
        delegate: RowLayout {
            required property var modelData
            Layout.fillWidth: true
            Kirigami.Icon { source: "user-identity"; implicitWidth: Kirigami.Units.iconSizes.small; implicitHeight: implicitWidth }
            QQC2.Label {
                Layout.fillWidth: true
                text: (modelData.label || "face") + " · added " + new Date(modelData.time * 1000).toLocaleDateString()
            }
            QQC2.ToolButton {
                icon.name: "edit-delete"
                text: "Remove"
                display: QQC2.AbstractButton.IconOnly
                QQC2.ToolTip.text: "Remove this face"
                QQC2.ToolTip.visible: hovered
                enabled: (sec.f.models || []).length > 1 || !sec.f.enabled
                onClicked: Backend.removeFace(modelData.id)
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        QQC2.TextField {
            id: label
            placeholderText: "Label, e.g. glasses"
            Layout.preferredWidth: Kirigami.Units.gridUnit * 10
            maximumLength: 24
        }
        QQC2.Button {
            text: Backend.faceBusy ? "Look at the camera…" : "Add a face"
            icon.name: "list-add-user"
            enabled: !Backend.faceBusy
            onClicked: { Backend.addFace(label.text); label.text = "" }
        }
        QQC2.BusyIndicator { running: Backend.faceBusy; visible: running; implicitHeight: Kirigami.Units.iconSizes.medium; implicitWidth: implicitHeight }
    }

    QQC2.Switch {
        text: "Keep a snapshot of failed attempts"
        checked: sec.f.save_failed === true
        onToggled: Backend.setFaceOptions(sec.f.enabled === true, sec.f.certainty || 3.5, checked)
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: "IR photos of anyone who tries and fails, readable only by an admin (/var/log/howdy/snapshots)."
            + (sec.f.ir_emitter ? "" : " Note: the IR light helper isn't installed, so face unlock may stop working after a restart.")
    }
}
