import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

// The custom profile: a firmware profile to start from, power limits and fan curves.
// Edits go into a draft; Apply sends it to tailwind-g14d (which applies it at once when Custom
// is the active profile).
Kirigami.ScrollablePage {
    id: page
    title: "Performance"

    // Deep copy of Backend.custom being edited. Unapplied edits survive switching tabs:
    // the window keeps them in `store.perfDraft`.
    property var store: null
    property var draft: clone(Backend.custom)
    Component.onCompleted: if (store && store.perfDraft) draft = clone(store.perfDraft)
    readonly property bool dirty: isDirty(draft)
    property string fan: "cpu"

    // Limits under the firmware minimum (set in the CPU through RyzenAdj) are an explicit
    // choice: by default the sliders stop at the firmware's minimum, so sliding all the
    // way left (or Peak pushing the others down) can't quietly save 5 W limits.
    readonly property var wattKeys: ["pl1", "pl2", "pl3"]
    function belowMin(d, k) {
        const r = Backend.limitRanges[k] || {}
        return d[k] !== null && d[k] !== undefined && r.min > 0 && d[k] < r.min
    }
    readonly property bool draftBelow: wattKeys.some(k => belowMin(draft, k))
    property bool allowLowChoice: false
    readonly property bool allowLow: Backend.lowPowerLimits && (allowLowChoice || draftBelow)
    function setAllowLow(on) {
        allowLowChoice = on
        if (on) return
        let d = clone(draft)
        for (const k of wattKeys)
            if (belowMin(d, k)) d[k] = Backend.limitRanges[k].min
        draft = d
    }

    function isDirty(d) { return JSON.stringify(normalize(d)) !== JSON.stringify(normalize(Backend.custom)) }
    onDraftChanged: if (store) store.perfDraft = isDirty(draft) ? draft : null

    function clone(o) { return JSON.parse(JSON.stringify(o || {})) }
    function normalize(o) {
        const k = ["base", "pl1", "pl2", "pl3", "nv_temp_target", "fan_cpu", "fan_gpu"]
        let r = {}
        for (const key of k) r[key] = (o && o[key] !== undefined) ? o[key] : null
        return r
    }
    function setField(key, value) {
        let d = clone(draft)
        d[key] = value
        draft = d
    }

    // Power limits keep PL1 <= PL2 <= PL3: raising one pushes the ones above it up, lowering
    // one pushes the ones below it down (a limit on Default counts as its default value).
    function setLimit(key, value) {
        const order = ["pl1", "pl2", "pl3"]
        let d = clone(draft)
        d[key] = value
        const i = order.indexOf(key)
        if (i >= 0) {
            const has = k => (Backend.limitRanges[k] || {}).max > 0
            const val = k => (d[k] !== null && d[k] !== undefined) ? d[k] : (Backend.limitRanges[k] || {}).default
            for (let j = i + 1; j < order.length; ++j)
                if (has(order[j]) && val(order[j]) < val(order[j - 1])) d[order[j]] = val(order[j - 1])
            for (let j = i - 1; j >= 0; --j)
                if (has(order[j]) && val(order[j]) > val(order[j + 1])) d[order[j]] = val(order[j + 1])
        }
        draft = d
    }

    Connections {
        target: Backend
        function onChanged() {
            if (!page.dirty) page.draft = page.clone(Backend.custom)
        }
    }

    // Firmware's current curve for a fan, from the status ([[t, p] x 8]).
    function firmwareCurve(name) {
        for (const f of Backend.fanCurves)
            if (f.fan === name) return f.points
        return []
    }
    function curveFor(name) {
        const c = draft["fan_" + name]
        return (c && c.length === 8) ? c : firmwareCurve(name)
    }

    readonly property var presets: ({
        silent: [[45, 0], [55, 20], [62, 45], [70, 75], [77, 100], [83, 125], [88, 160], [95, 230]],
        cool: [[40, 40], [50, 70], [58, 95], [65, 120], [72, 150], [78, 185], [84, 215], [90, 255]],
        max: [[30, 255], [31, 255], [32, 255], [33, 255], [34, 255], [35, 255], [36, 255], [37, 255]]
    })

    component LimitRow: ColumnLayout {
        id: row
        property string key
        property string label
        property string hint
        property string unit: "W"
        readonly property var range: Backend.limitRanges[key] || ({ min: 0, max: 0, default: 0, current: 0 })
        // watts limits can go under the firmware minimum through the SMU (tailwind-g14d floor: 5 W)
        readonly property int low: (unit === "W" && page.allowLow) ? 5 : range.min
        readonly property bool belowFirmware: !isDefault && page.draft[key] < range.min
        readonly property bool isDefault: page.draft[key] === null || page.draft[key] === undefined
        readonly property bool overMax: !isDefault && page.draft[key] > range.max
        visible: range.max > 0
        Layout.fillWidth: true
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            QQC2.Label {
                text: row.label
                font.bold: true
            }
            QQC2.Label {
                text: row.hint
                opacity: 0.7
                Layout.fillWidth: true
                elide: Text.ElideRight
            }
            QQC2.CheckBox {
                text: "Default"
                checked: row.isDefault
                onToggled: checked ? page.setField(row.key, null) : page.setLimit(row.key, row.range.current)
            }
        }
        RowLayout {
            Layout.fillWidth: true
            QQC2.Slider {
                id: slider
                Layout.fillWidth: true
                enabled: !row.isDefault
                from: row.low
                to: Math.max(row.range.max, row.low + 1)
                stepSize: 1
                snapMode: QQC2.Slider.SnapAlways
                value: row.isDefault ? row.range.default : Math.min(page.draft[row.key], row.range.max)
                onMoved: page.setLimit(row.key, Math.round(value))
            }
            QQC2.Label {
                text: (row.isDefault ? row.range.default : page.draft[row.key]) + " " + row.unit
                Layout.minimumWidth: Kirigami.Units.gridUnit * 3
                horizontalAlignment: Text.AlignRight
            }
        }
        QQC2.Label {
            visible: row.belowFirmware
            text: "Below the firmware's " + row.range.min + " W minimum: set directly in the CPU (like G-Helper) and re-applied every 10 s."
            font: Kirigami.Theme.smallFont
            color: Kirigami.Theme.neutralTextColor
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        QQC2.Label {
            visible: row.overMax
            text: "Up to " + row.range.max + " " + row.unit + " right now (" + (Backend.onAc ? "plugged in" : "on battery") + "); the rest applies when allowed."
            font: Kirigami.Theme.smallFont
            color: Kirigami.Theme.neutralTextColor
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: true
            type: Backend.customActive ? Kirigami.MessageType.Positive : Kirigami.MessageType.Information
            text: Backend.customActive
                ? "Custom is the active power profile. Applied changes take effect immediately."
                : "Build your own profile here, then apply it. Pressing Fn+F5 or picking another profile switches back to the built-in fan and power settings."
        }

        Section {
            title: "Start from"
            subtitle: "The firmware profile underneath: it sets the CPU's power-saving behaviour and anything you leave on Default."
            Segmented {
                current: page.draft.base || "balanced"
                options: [
                    { value: "quiet", label: "Quiet", icon: "battery-profile-powersave" },
                    { value: "balanced", label: "Balanced", icon: "battery-profile-balanced" },
                    { value: "performance", label: "Performance", icon: "battery-profile-performance" }
                ]
                onPicked: value => page.setField("base", value)
            }
        }

        Section {
            title: "Power limits"
            LimitRow { key: "pl1"; label: "Sustained"; hint: "PL1 · what the CPU can draw indefinitely" }
            LimitRow { key: "pl2"; label: "Boost"; hint: "PL2 · short bursts, about a minute" }
            LimitRow { key: "pl3"; label: "Peak"; hint: "PL3 · the first few seconds" }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: "Sustained ≤ Boost ≤ Peak: moving one past another moves that one along."
            }
            QQC2.Switch {
                visible: Backend.lowPowerLimits
                text: "Allow limits below the firmware minimum"
                checked: page.allowLow
                onToggled: page.setAllowLow(checked)
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: page.draftBelow
                type: Kirigami.MessageType.Warning
                text: "Limits this low hold the whole processor back: everything feels slow and games stutter. Meant for squeezing out battery life while reading or writing. Turn the switch off to go back to the firmware's minimum."
            }
            LimitRow { key: "nv_temp_target"; label: "NVIDIA temp target"; hint: "the GPU slows down above this"; unit: "°C" }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: Backend.onAc
                    ? "Ranges are what the firmware allows plugged in."
                    : "On battery the firmware caps every limit at 35 W. Higher values you've set return when you plug in."
            }
        }

        Section {
            title: "Fans"
            RowLayout {
                Layout.fillWidth: true
                Segmented {
                    Layout.fillWidth: false
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 10
                    current: page.fan
                    options: [{ value: "cpu", label: "CPU fan" }, { value: "gpu", label: "GPU fan" }]
                    onPicked: value => page.fan = value
                }
                Item { Layout.fillWidth: true }
                QQC2.Label {
                    readonly property int rpm: Backend.fans.length > (page.fan === "cpu" ? 0 : 1) ? Backend.fans[page.fan === "cpu" ? 0 : 1] : 0
                    // 0 can also mean the fan's speed isn't reported (seen on the GPU fan)
                    text: rpm + " RPM now"
                    opacity: 0.7
                }
            }
            FanCurveEditor {
                id: editor
                points: page.curveFor(page.fan)
                currentTemp: page.fan === "cpu" ? Backend.cpuTemp : -1
                onEdited: pts => page.setField("fan_" + page.fan, pts)
            }
            RowLayout {
                Layout.fillWidth: true
                QQC2.Label { text: "Presets:"; opacity: 0.7 }
                QQC2.Button {
                    text: "Built-in"
                    QQC2.ToolTip.text: "The starting profile's own curve"
                    QQC2.ToolTip.visible: hovered
                    onClicked: page.setField("fan_" + page.fan, null)
                }
                QQC2.Button { text: "Silent"; onClicked: page.setField("fan_" + page.fan, page.presets.silent) }
                QQC2.Button { text: "Cool"; onClicked: page.setField("fan_" + page.fan, page.presets.cool) }
                QQC2.Button { text: "Full speed"; onClicked: page.setField("fan_" + page.fan, page.presets.max) }
            }
            RowLayout {
                Layout.fillWidth: true
                Item { Layout.fillWidth: true }
                QQC2.Button {
                    readonly property string other: page.fan === "cpu" ? "gpu" : "cpu"
                    text: page.fan === "cpu" ? "Copy to GPU fan" : "Copy to CPU fan"
                    icon.name: "edit-copy"
                    onClicked: page.setField("fan_" + other, page.clone(page.curveFor(page.fan)))
                }
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: (page.fan === "cpu" ? "CPU fan: " : "GPU fan: ")
                    + (page.draft["fan_" + page.fan] ? "your curve. " : "built-in curve of the current profile. ")
                    + "Each fan has its own curve. Drag the points. For safety the fan always runs at least 20 % from 85 °C and 30 % at the last point."
            }
        }

    }

    // Always visible, so edits never sit unapplied at the bottom of the page.
    footer: QQC2.ToolBar {
        RowLayout {
            anchors.fill: parent
            Kirigami.Icon {
                visible: page.dirty
                source: "document-edit"
                implicitWidth: Kirigami.Units.iconSizes.small
                implicitHeight: implicitWidth
            }
            QQC2.Label {
                text: page.dirty ? "Unsaved changes" : (Backend.customActive ? "Custom is active" : "")
                opacity: page.dirty ? 1 : 0.7
                font.bold: page.dirty
                Layout.fillWidth: true
                elide: Text.ElideRight
            }
            QQC2.Button {
                text: "Revert"
                icon.name: "edit-undo"
                enabled: page.dirty
                onClicked: page.draft = page.clone(Backend.custom)
            }
            QQC2.Button {
                text: Backend.customActive ? "Apply" : "Apply and use Custom"
                icon.name: "dialog-ok-apply"
                highlighted: true
                enabled: page.dirty || !Backend.customActive
                onClicked: Backend.setCustomProfile(page.normalize(page.draft), true)
            }
        }
    }
}
