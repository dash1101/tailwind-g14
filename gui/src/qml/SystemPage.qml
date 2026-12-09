import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

Kirigami.ScrollablePage {
    title: "System"

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Section {
            title: "Battery"
            Kirigami.FormLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Kirigami.FormData.label: "Health:"
                    text: Backend.energyDesignWh > 0
                        ? Math.round(Backend.energyFullWh / Backend.energyDesignWh * 100) + "% (" + Backend.energyFullWh.toFixed(1) + " of " + Backend.energyDesignWh.toFixed(0) + " Wh when new)"
                        : "Unknown"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Charge now:"
                    text: Backend.energyWh.toFixed(1) + " of " + Backend.energyFullWh.toFixed(1) + " Wh"
                        + (Backend.energyDesignWh > 0 ? " · " + (Backend.energyDesignWh - Backend.energyFullWh).toFixed(1) + " Wh lost to wear" : "")
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Right now:"
                    text: {
                        const s = Backend.batteryStatus
                        const w = Backend.watts.toFixed(1) + " W"
                        return s === "Charging" ? "Charging at +" + w
                             : s === "Discharging" ? "Discharging at −" + w
                             : s === "Full" ? "Full" : "Not charging (" + s.toLowerCase() + ")"
                    }
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Charger:"
                    visible: Backend.chargerKind !== ""
                    text: Backend.chargerKind
                        + (Backend.chargerWatts > 0 ? " · " + Backend.chargerWatts.toFixed(0) + " W" : "")
                        + (Backend.chargerAmps > 0 ? " · " + Backend.chargerAmps.toFixed(1) + " A" : "")
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Voltage:"
                    visible: Backend.batteryVolts > 0
                    text: Backend.batteryVolts.toFixed(2) + " V"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Charge cycles:"
                    visible: Backend.batteryCycles > 0
                    text: Backend.batteryCycles
                }
                RowLayout {
                    Kirigami.FormData.label: "Charge limit:"
                    QQC2.Slider {
                        id: limit
                        from: 50; to: 100; stepSize: 5
                        snapMode: QQC2.Slider.SnapAlways
                        value: Backend.chargeLimit
                        enabled: Backend.daemonAvailable
                        onPressedChanged: if (!pressed && value !== Backend.chargeLimit) Backend.setChargeLimit(value)
                    }
                    QQC2.Label { text: Math.round(limit.value) + "%" }
                }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: "Stopping below 100% slows battery wear when the laptop is mostly plugged in."
            }
        }

        SoundSection {}

        FaceSection {}

        Section {
            title: "Touchpad gestures"
            visible: Backend.refreshAvailable // the tray handles them
            QQC2.Switch {
                text: "Three-finger swipe up/down changes the volume"
                checked: Backend.gestureSwipe
                onToggled: Backend.setGestures(Backend.gestureStep, checked, Backend.gestureTap)
            }
            GridLayout {
                enabled: Backend.gestureSwipe
                Layout.leftMargin: Kirigami.Units.gridUnit * 2
                Layout.fillWidth: true
                columns: 2
                QQC2.Label { text: "Step:"; opacity: 0.7 }
                Segmented {
                    Layout.fillWidth: true
                    current: Backend.gestureStep
                    options: [{ value: 1, label: "1 %" }, { value: 2, label: "2 %" }, { value: 5, label: "5 %" }, { value: 10, label: "10 %" }]
                    onPicked: value => Backend.setGestures(value, Backend.gestureSwipe, Backend.gestureTap)
                }
                QQC2.Label { text: "Speed:"; opacity: 0.7 }
                Segmented {
                    Layout.fillWidth: true
                    current: Backend.gestureSpeed
                    options: [{ value: 1, label: "Slower" }, { value: 2, label: "Normal" }, { value: 3, label: "Faster" }]
                    onPicked: value => Backend.setGestureSpeed(value)
                }
                QQC2.Label {
                    Layout.columnSpan: 2
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font: Kirigami.Theme.smallFont
                    opacity: 0.7
                    text: "Speed is how far your fingers travel per percent, whatever the step: smaller steps just update more often. 2 % feels like Windows."
                }
            }
            QQC2.Switch {
                text: "Three-finger tap mutes (instead of a middle click)"
                checked: Backend.gestureTap
                onToggled: Backend.setGestures(Backend.gestureStep, Backend.gestureSwipe, checked)
            }
        }

        Section {
            title: "Sleep"
            subtitle: Backend.hibernateLocked
                ? "Asleep the laptop still uses about 1 W (a third of the battery per day). Game mode can't hibernate, so instead it can shut down cleanly after a while on battery."
                : "Asleep the laptop still uses about 1 W (a third of the battery per day). Hibernating saves everything to disk and uses nothing; waking takes a few seconds longer."

            // Hibernation mode (or Secure Boot off)
            QQC2.Label { visible: !Backend.hibernateLocked; text: "Hibernate after sleeping for:"; opacity: 0.7 }
            Segmented {
                visible: !Backend.hibernateLocked
                maxColumns: 5
                current: Backend.hibernateAfter
                options: [
                    { value: 0, label: "Never" },
                    { value: 30, label: "30 min" },
                    { value: 60, label: "1 hour" },
                    { value: 120, label: "2 hours" },
                    { value: 240, label: "4 hours" }
                ]
                onPicked: value => Backend.setHibernate(value, Backend.hibernateOnAc)
            }
            QQC2.Switch {
                text: "Also when plugged in"
                visible: !Backend.hibernateLocked
                enabled: Backend.hibernateAfter > 0
                checked: Backend.hibernateOnAc
                onToggled: Backend.setHibernate(Backend.hibernateAfter, checked)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                visible: !Backend.hibernateLocked && Backend.hibernateAfter > 0
                text: "Also hibernates when the battery is almost empty (6 %)."
                    + (Backend.hibernateBlockers.length
                        ? " Before hibernating, " + Backend.hibernateBlockers.join(", ") + " will be closed: it keeps secrets in memory that must not be written to disk."
                        : "")
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: !Backend.hibernateLocked && Backend.hibernateAfter > 0 && !Backend.hibernateConfigured
                type: Kirigami.MessageType.Information
                text: "Hibernation starts working after the next restart."
            }

            // Game mode: shut down instead
            QQC2.Label { visible: Backend.hibernateLocked; text: "Shut down after sleeping on battery for:"; opacity: 0.7 }
            Segmented {
                visible: Backend.hibernateLocked
                maxColumns: 5
                current: Backend.shutdownAfter
                options: [
                    { value: 0, label: "Never" },
                    { value: 60, label: "1 hour" },
                    { value: 120, label: "2 hours" },
                    { value: 240, label: "4 hours" },
                    { value: 480, label: "8 hours" }
                ]
                onPicked: value => Backend.setShutdownAfter(value)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                visible: Backend.hibernateLocked
                text: "It stays asleep while updates are installing, a virtual machine is running or an app asked not to be interrupted (a download or a call), and checks again later. "
                    + "Plasma reopens your apps at the next login and browsers restore their tabs, but unsaved work is lost. "
                    + "When the battery is almost empty (6 %) it warns you, then shuts down a minute later."
            }
        }

        Section {
            visible: Backend.bootMode !== ""
            title: "Game mode and Hibernation mode"
            subtitle: "Game mode is full Secure Boot, for games whose anti-cheat requires it; Linux then refuses to hibernate. "
                + "Hibernation mode keeps Secure Boot on in the BIOS but stops the boot loader from checking signatures: hibernation works, and those games refuse to start. "
                + "Switching takes a restart and a quick confirmation on a blue screen."
            Segmented {
                visible: Backend.bootMode !== "off"
                enabled: !Backend.bootModeBusy
                maxColumns: 2
                current: Backend.bootModePending !== "" ? Backend.bootModePending : Backend.bootMode
                options: [
                    { value: "game", label: "Game mode" },
                    { value: "hibernation", label: "Hibernation mode" }
                ]
                onPicked: value => Backend.setBootMode(value)
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: Backend.bootMode === "off"
                type: Kirigami.MessageType.Information
                text: "Secure Boot is off in the BIOS, so hibernation works and games that require Secure Boot refuse to start. Turn it on in the BIOS to use Game mode."
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: Backend.bootModePending !== ""
                type: Kirigami.MessageType.Warning
                text: (Backend.bootModePending === "game" ? "Game mode" : "Hibernation mode") + " starts after you restart and confirm it:<br>"
                    + "1. A blue screen appears before Linux starts: press any key within 10 seconds (missed it? restart again).<br>"
                    + "2. Choose <b>Change Secure Boot state</b>.<br>"
                    + "3. Each time it asks for a character of the password, type <b>1</b> and press Enter.<br>"
                    + "4. Choose <b>Yes</b>, then <b>Reboot</b>.<br>"
                    + "Changed your mind? Pick " + (Backend.bootMode === "game" ? "Game mode" : "Hibernation mode") + " again to cancel."
            }
        }

        Section {
            title: "Display"
            QQC2.Switch {
                text: "Panel overdrive when plugged in"
                checked: Backend.overdriveAc
                enabled: Backend.daemonAvailable
                onToggled: Backend.setOverdrive(checked, Backend.overdriveBattery)
            }
            QQC2.Switch {
                text: "Panel overdrive on battery"
                checked: Backend.overdriveBattery
                enabled: Backend.daemonAvailable
                onToggled: Backend.setOverdrive(Backend.overdriveAc, checked)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: "Overdrive makes fast motion sharper and uses a little more power."
            }
        }

        Section {
            title: "Processor"
            Kirigami.FormLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Kirigami.FormData.label: "Energy preference:"
                    text: Backend.epp.replace(/_/g, " ")
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Turbo boost:"
                    text: Backend.boost ? "On" : "Off"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Power limits:"
                    text: Backend.limits
                }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: "Set by the power profile. Custom limits and fan curves are coming."
            }
        }

        Section {
            title: "Sensors"
            last: true
            Kirigami.FormLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Kirigami.FormData.label: "CPU:"
                    text: Backend.cpuTemp.toFixed(0) + " °C"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Radeon GPU:"
                    text: Backend.igpuTemp.toFixed(0) + " °C"
                }
                QQC2.Label {
                    Kirigami.FormData.label: "Fans:"
                    text: Backend.fans.length ? Backend.fans.map(r => r + " rpm").join(" · ") : "—"
                }
            }
        }
    }
}
