import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

Kirigami.ScrollablePage {
    title: "Graphics"

    readonly property var modes: [
        { value: "auto", title: "Auto", icon: "battery-profile-balanced",
          text: "The NVIDIA GPU powers itself fully down whenever nothing uses it, and wakes in about a second for games and apps that ask for it. Best for everyday use." },
        { value: "eco", title: "Eco", icon: "battery-profile-powersave",
          text: "Apps are not allowed to use the NVIDIA GPU, so nothing can wake it. Applies instantly, no restart. Games run on the Radeon 780M." },
        { value: "integrated", title: "Integrated", icon: "system-shutdown",
          text: "The NVIDIA GPU is switched off in firmware and disappears from the system. Takes effect after a restart, and switching back needs one too." },
        { value: "ultimate", title: "Ultimate", icon: "speedometer",
          text: "The screen is wired straight to the NVIDIA GPU (MUX switch) and every app uses it: best for games, no Radeon in between. Takes effect after a restart. Uses much more power: expect 2 to 3 hours on battery. If the screen ever stays black, pick \"switch GPU back to Hybrid\" in the boot menu." }
    ]

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: !Backend.daemonAvailable
            type: Kirigami.MessageType.Error
            text: "The tailwind-g14d service is not running."
        }

        Section {
            title: "NVIDIA GPU mode"
            Repeater {
                model: modes
                delegate: QQC2.ItemDelegate {
                    id: card
                    required property var modelData
                    Layout.fillWidth: true
                    enabled: Backend.daemonAvailable
                    highlighted: Backend.gpuMode === modelData.value
                    onClicked: if (!highlighted) Backend.setGpuMode(modelData.value)
                    contentItem: RowLayout {
                        spacing: Kirigami.Units.largeSpacing
                        QQC2.RadioButton {
                            checked: card.highlighted
                            onClicked: card.clicked()
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            QQC2.Label {
                                text: card.modelData.title
                                font.bold: true
                            }
                            QQC2.Label {
                                Layout.fillWidth: true
                                text: card.modelData.text
                                wrapMode: Text.Wrap
                                opacity: 0.8
                            }
                        }
                    }
                }
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: Backend.gpuState === "active" && Backend.gpuRtd3 === "Not supported" && Backend.gpuMux !== "dgpu"
                type: Kirigami.MessageType.Warning
                text: "The NVIDIA GPU's automatic power-down didn't start this boot, so it is drawing about 2.5 W. Restart to fix it."
                actions: Kirigami.Action {
                    text: "Restart…"
                    icon.name: "system-reboot"
                    onTriggered: Backend.restart()
                }
            }
            QQC2.Switch {
                text: "Use Eco automatically on battery"
                enabled: Backend.daemonAvailable && Backend.gpuMode === "auto"
                checked: Backend.ecoOnBattery
                onToggled: Backend.setEcoOnBattery(checked)
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: Backend.gpuLocked && !Backend.gpuLockEffective && Backend.gpuPending === ""
                type: Kirigami.MessageType.Warning
                text: "Restart once for Eco to fully take effect: a driver setting changed, and until then apps can still wake the GPU."
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: Backend.gpuPending !== ""
                type: Kirigami.MessageType.Information
                text: Backend.gpuPendingText
                actions: Kirigami.Action {
                    text: "Restart…"
                    icon.name: "system-reboot"
                    onTriggered: Backend.restart()
                }
            }
        }

        Section {
            title: "Status"
            Kirigami.FormLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Kirigami.FormData.label: "State:"
                    text: Backend.gpuState === "off" ? "Powered off"
                        : Backend.gpuState === "asleep" ? "Asleep (D3cold, no power)" : "Active"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Power management:"
                    visible: Backend.gpuRtd3 !== ""
                    text: Backend.gpuRtd3
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Apps using it:"
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: Backend.gpuApps.length ? Backend.gpuApps.join(", ") : "None"
                }
            }
        }

        Section {
            title: "Good to know"
            last: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                opacity: 0.8
                text: "The HDMI port and one USB-C port's video output are wired to the NVIDIA GPU. Use Auto when you connect an external monitor there.\n\nTo run a specific app on the NVIDIA GPU in Auto mode, start it with prime-run, or in Steam set the game's launch options to: prime-run %command%"
            }
        }
    }
}
