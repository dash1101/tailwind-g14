import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

Kirigami.ScrollablePage {
    title: "Overview"

    function hm(h) {
        if (h < 0) return ""
        const m = Math.round(h * 60)
        return m >= 60 ? Math.floor(m / 60) + "h " + String(m % 60).padStart(2, "0") + "m" : m + "m"
    }

    readonly property real avgWatts: {
        const v = Backend.wattsHistory
        return v.length ? v.reduce((a, b) => a + b, 0) / v.length : 0
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: !Backend.daemonAvailable
            type: Kirigami.MessageType.Error
            text: "The tailwind-g14d service is not running, so GPU and battery details are unavailable. Check it with: systemctl status tailwind-g14d"
        }

        // Notices after updates (tailwind-g14-update-check)
        Repeater {
            model: Backend.notices
            delegate: Kirigami.InlineMessage {
                required property string modelData
                Layout.fillWidth: true
                visible: true
                type: Kirigami.MessageType.Warning
                text: modelData
            }
        }

        // Battery header
        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing
            Kirigami.Icon {
                source: {
                    const level = Math.min(100, Math.round(Backend.batteryPercent / 10) * 10)
                    return "battery-" + String(level).padStart(3, "0") + (Backend.batteryStatus === "Charging" ? "-charging" : "")
                }
                implicitWidth: Kirigami.Units.iconSizes.huge
                implicitHeight: implicitWidth
            }
            ColumnLayout {
                spacing: 0
                Kirigami.Heading {
                    level: 1
                    text: Backend.batteryPercent + "%"
                }
                QQC2.Label {
                    text: {
                        const s = Backend.batteryStatus
                        const t = hm(Backend.hoursLeft)
                        if (s === "Discharging") return "On battery" + (t ? " · " + t + " left" : "")
                        if (s === "Charging") return "Charging" + (t ? " · full in " + t : "")
                        return "Plugged in"
                    }
                    opacity: 0.8
                }
            }
            Item { Layout.fillWidth: true }
            ColumnLayout {
                spacing: 0
                Kirigami.Heading {
                    level: 2
                    Layout.alignment: Qt.AlignRight
                    readonly property bool charging: Backend.batteryStatus === "Charging"
                    text: (Backend.batteryStatus === "Discharging" ? "−" : charging ? "+" : "") + Backend.watts.toFixed(1) + " W"
                    color: charging ? Kirigami.Theme.positiveTextColor : Kirigami.Theme.textColor
                }
                QQC2.Label {
                    Layout.alignment: Qt.AlignRight
                    text: Backend.batteryStatus === "Charging" ? "into the battery"
                        : Backend.batteryStatus === "Discharging" ? "from the battery" : "battery idle"
                    opacity: 0.7
                }
            }
        }
        Sparkline {
            Layout.fillWidth: true
            values: Backend.wattsHistory
        }
        QQC2.Label {
            Layout.fillWidth: true
            text: "Average " + avgWatts.toFixed(2) + " W over the last " + Math.max(1, Math.round(Backend.wattsHistory.length * 2 / 60)) + " min"
            font: Kirigami.Theme.smallFont
            opacity: 0.7
        }
        // Where the power goes / comes from
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            readonly property bool hasPkg: Backend.packageWatts >= 0
            readonly property string pkg: hasPkg ? "Processor & graphics " + Backend.packageWatts.toFixed(1) + " W" : ""
            text: {
                const s = Backend.batteryStatus
                if (s === "Discharging") {
                    if (!hasPkg) return ""
                    const rest = Math.max(0, Backend.watts - Backend.packageWatts)
                    return pkg + " · screen, Wi-Fi, memory & the rest " + rest.toFixed(1) + " W"
                }
                let charger = Backend.chargerKind !== "" ? Backend.chargerKind : "Charger"
                if (Backend.chargerWatts > 0) {
                    const laptop = s === "Charging" ? Backend.chargerWatts - Backend.watts : Backend.chargerWatts
                    return charger + " " + Backend.chargerWatts.toFixed(0) + " W → laptop " + Math.max(0, laptop).toFixed(1)
                        + " W" + (s === "Charging" ? " + battery " + Backend.watts.toFixed(1) + " W" : "") + (hasPkg ? " · " + pkg : "")
                }
                if (Backend.chargerAmps > 0) charger += " (" + Backend.chargerAmps.toFixed(1) + " A)"
                return charger + (hasPkg ? " · " + pkg : "")
            }
            visible: text !== ""
            opacity: 0.8
        }
        Kirigami.Separator { Layout.fillWidth: true }

        Section {
            title: "Power profile"
            Segmented {
                current: Backend.profile
                options: [
                    { value: "power-saver", label: "Quiet", icon: "battery-profile-powersave" },
                    { value: "balanced", label: "Balanced", icon: "battery-profile-balanced" },
                    { value: "performance", label: "Performance", icon: "battery-profile-performance" },
                    { value: "custom", label: "Custom", icon: "configure" }
                ]
                onPicked: value => Backend.setProfile(value)
            }
        }

        Section {
            title: "NVIDIA GPU"
            Segmented {
                enabled: Backend.daemonAvailable
                current: Backend.gpuMode
                options: [
                    { value: "auto", label: "Auto" },
                    { value: "eco", label: "Eco" },
                    { value: "integrated", label: "Integrated" },
                    { value: "ultimate", label: "Ultimate" }
                ]
                onPicked: value => Backend.setGpuMode(value)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                opacity: 0.8
                text: {
                    let s = Backend.gpuMux === "dgpu" ? "Drives the screen (Ultimate)"
                          : Backend.gpuState === "off" ? "Powered off"
                          : Backend.gpuState === "asleep" ? "Asleep, using no power" : "Active"
                    if (Backend.gpuLocked) s += " · locked, apps use the Radeon"
                    if (Backend.gpuApps.length) s += " · in use by " + Backend.gpuApps.join(", ")
                    return s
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
            title: "Refresh rate"
            visible: Backend.refreshAvailable
            Segmented {
                current: Backend.refreshHz
                options: Backend.refreshRates.map(hz => ({ value: hz, label: hz + " Hz" }))
                onPicked: value => Backend.setRefreshRate(value)
            }
            QQC2.CheckBox {
                text: "Automatic: 60 Hz on battery, highest when plugged in"
                checked: Backend.autoRefresh
                onToggled: Backend.setAutoRefresh(checked)
            }
            QQC2.Label {
                text: "Adaptive sync"
                visible: Backend.vrrPolicy !== ""
                Layout.topMargin: Kirigami.Units.smallSpacing
            }
            Segmented {
                visible: Backend.vrrPolicy !== ""
                current: Backend.vrrPolicy
                options: [
                    { value: "never", label: "Off" },
                    { value: "automatic", label: "Games only" },
                    { value: "always", label: "Always" }
                ]
                onPicked: value => Backend.setVrr(value)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: Backend.vrrPolicy !== ""
                    ? "Always lets the screen slow down to 58 Hz when nothing moves and speed up when it does."
                    : "Adaptive (dynamic) refresh needs the Plasma (Wayland) session."
            }
        }

        Section {
            title: "Keyboard light"
            last: true
            visible: Backend.kbdMax > 0
            Segmented {
                current: Backend.kbdLevel
                options: Backend.kbdMax === 3
                    ? [{ value: 0, label: "Off" }, { value: 1, label: "Low" }, { value: 2, label: "Medium" }, { value: 3, label: "High" }]
                    : Array.from({ length: Backend.kbdMax + 1 }, (_, i) => ({ value: i, label: String(i) }))
                onPicked: value => Backend.setKbd(value)
            }
            KeyboardLighting {
                visible: Backend.daemonAvailable
            }
        }
    }
}
