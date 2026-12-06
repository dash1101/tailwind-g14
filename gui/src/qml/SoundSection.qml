import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

// Speaker sound profiles + 10-band EQ (tray -> PipeWire filter). Moving a band makes a
// Custom profile starting from what is shown.
Section {
    id: sec
    title: "Sound"
    subtitle: "Tuning for the built-in speakers, done inside PipeWire: about 1 % of one CPU core while audio plays, nothing when it's silent (no measurable battery cost)."
    visible: Backend.soundAvailable

    readonly property var bandLabels: ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"]
    readonly property bool isCustom: Backend.soundProfile === "custom"

    function setBand(i, value) {
        let c = (Backend.soundBands || []).map(v => Number(v))
        while (c.length < 10) c.push(0)
        c[i] = Math.round(value * 2) / 2
        Backend.setSound("custom", c, Backend.soundHeadphones)
    }

    Segmented {
        maxColumns: 5
        current: Backend.soundProfile
        options: [
            { value: "speakers", label: "Speakers" },
            { value: "bass", label: "Bass" },
            { value: "voice", label: "Voice" },
            { value: "flat", label: "Flat" },
            { value: "custom", label: "Custom" }
        ]
        onPicked: value => Backend.setSound(value, Backend.soundCustom, Backend.soundHeadphones)
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: ({
            speakers: "Tuned for the G14's speakers: keeps deep bass they can't play out, fills the upper bass, clears boxy mids, adds presence and air.",
            bass: "More low end, for music and games.",
            voice: "Clearer speech for calls, videos and podcasts.",
            flat: "No processing (full volume headroom).",
            custom: "Your own curve. Drag the bands below."
        })[Backend.soundProfile] || ""
    }

    // EQ: 10 vertical sliders, -12..+12 dB
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.smallSpacing
        spacing: 0
        Repeater {
            model: 10
            delegate: Item {
                id: band
                required property int index
                Layout.fillWidth: true
                Layout.preferredWidth: 1 // equal shares of the width
                implicitHeight: col.implicitHeight
                ColumnLayout {
                    id: col
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: 2
                    QQC2.Label {
                        Layout.alignment: Qt.AlignHCenter
                        readonly property real v: Number((Backend.soundBands || [])[band.index] || 0)
                        text: (v > 0 ? "+" : "") + v.toFixed(v % 1 ? 1 : 0)
                        font: Kirigami.Theme.smallFont
                        opacity: v === 0 ? 0.5 : 1
                    }
                    QQC2.Slider {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredHeight: Kirigami.Units.gridUnit * 7
                        orientation: Qt.Vertical
                        from: -12; to: 12; stepSize: 0.5
                        snapMode: QQC2.Slider.SnapAlways
                        value: Number((Backend.soundBands || [])[band.index] || 0)
                        opacity: sec.isCustom ? 1 : 0.6
                        onPressedChanged: if (!pressed) sec.setBand(band.index, value)
                    }
                    QQC2.Label {
                        Layout.alignment: Qt.AlignHCenter
                        text: sec.bandLabels[band.index]
                        font: Kirigami.Theme.smallFont
                        opacity: 0.7
                    }
                }
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        QQC2.Switch {
            text: "Also on headphones"
            checked: Backend.soundHeadphones
            onToggled: Backend.setSound(Backend.soundProfile, Backend.soundCustom, checked)
        }
        Item { Layout.fillWidth: true }
        QQC2.Label {
            text: Backend.onHeadphones ? (Backend.soundHeadphones ? "Headphones: tuned" : "Headphones: flat") : "Playing on speakers"
            opacity: 0.7
            font: Kirigami.Theme.smallFont
        }
        QQC2.Button {
            visible: sec.isCustom
            text: "Reset"
            icon.name: "edit-undo"
            onClicked: Backend.setSound("custom", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Backend.soundHeadphones)
        }
    }
}
