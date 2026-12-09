import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

// An 8-point fan curve with draggable points. points: [[temp °C, pwm 0-255] x 8].
// Edits keep the curve valid by the daemon's rules (tailwind-hw fans::validate):
// temperatures stay in order, speed never falls as temperature rises (neighbours are
// pushed along), at least 20 % from 85 °C and 30 % at the last point.
//
// - Dragging works from the curve as it was when the point was pressed, so dragging a
//   point down and back up restores the neighbours it pushed along on the way. The page
//   can't take the drag over to scroll (that cancelled drags and snapped points back).
// - The point keeps its offset from the pointer (no jump on press) and moves in whole
//   degrees and whole percent.
// - Clicking a point selects it: the fields under the chart and the arrow keys (Shift: 5
//   at a time) set it exactly.
Item {
    id: ed
    // The curve to show (bound by the page; never assigned here, so switching fans,
    // Revert and saved changes always show up). A drag works on dragPoints and reports
    // the result through edited() when released.
    property var points: []
    property var dragPoints: null
    readonly property var shown: dragPoints || points
    readonly property bool valid: shown.length === 8
    property real currentTemp: -1
    property bool editable: true
    property int selected: -1
    signal edited(var points)

    readonly property int tMin: 20
    readonly property int tMax: 105
    readonly property int hotC: 85
    readonly property int hotMinPwm: 51
    readonly property int lastMinPwm: 77

    Layout.fillWidth: true
    implicitHeight: chart.height + (fields.visible ? fields.implicitHeight + Kirigami.Units.smallSpacing : 0)
    activeFocusOnTab: editable && valid
    onValidChanged: if (!valid) selected = -1

    readonly property real padL: Kirigami.Units.gridUnit * 2.2
    readonly property real padR: Kirigami.Units.gridUnit * 0.8
    readonly property real padT: Kirigami.Units.gridUnit * 0.6
    readonly property real padB: Kirigami.Units.gridUnit * 1.4
    readonly property real plotW: Math.max(1, width - padL - padR)
    readonly property real plotH: Math.max(1, chart.height - padT - padB)

    function px(t) { return padL + (t - tMin) / (tMax - tMin) * plotW }
    function py(p) { return padT + (1 - p / 255) * plotH }
    function tAt(x) { return tMin + (x - padL) / plotW * (tMax - tMin) }
    function pAt(y) { return (1 - (y - padT) / plotH) * 255 }
    function pct(p) { return Math.round(p / 2.55) }
    function pwmOf(percent) { return Math.round(percent * 2.55) }

    // Lowest speed allowed for point i at temperature t (percent).
    function floorPct(i, t) {
        let f = 0
        if (t >= hotC) f = pct(hotMinPwm)
        if (i === 7) f = Math.max(f, pct(lastMinPwm))
        return f
    }
    // Temperatures point i may take between its neighbours.
    function tLow(pts, i) { return i > 0 ? pts[i - 1][0] + 1 : tMin }
    function tHigh(pts, i) { return i < 7 ? pts[i + 1][0] - 1 : tMax }

    // Point i of `base` moved to (t °C, percent %), neighbours pushed to keep the speed rising.
    function moved(base, i, t, percent) {
        let pts = base.map(a => a.slice())
        t = Math.round(Math.max(tLow(pts, i), Math.min(tHigh(pts, i), t)))
        percent = Math.round(Math.max(floorPct(i, t), Math.min(100, percent)))
        const p = pwmOf(percent)
        pts[i] = [t, p]
        for (let j = i + 1; j < 8; ++j) pts[j][1] = Math.max(pts[j][1], p)
        for (let j = i - 1; j >= 0; --j) pts[j][1] = Math.min(pts[j][1], p)
        return pts
    }
    // A finished change (fields, keys): report it at once.
    function set(i, t, percent) {
        if (!valid || i < 0) return
        edited(moved(shown, i, t, percent))
    }
    function nudge(dt, dp) {
        if (selected < 0) return
        const pt = shown[selected]
        set(selected, pt[0] + dt, pct(pt[1]) + dp)
    }

    Keys.onPressed: event => {
        if (!editable || !valid) return
        const step = (event.modifiers & Qt.ShiftModifier) ? 5 : 1
        switch (event.key) {
        case Qt.Key_Left: nudge(-step, 0); break
        case Qt.Key_Right: nudge(step, 0); break
        case Qt.Key_Up: nudge(0, step); break
        case Qt.Key_Down: nudge(0, -step); break
        case Qt.Key_Escape: selected = -1; break
        default: return
        }
        event.accepted = true
    }
    onActiveFocusChanged: if (activeFocus && selected < 0 && valid) selected = 0

    onShownChanged: canvas.requestPaint()
    onCurrentTempChanged: canvas.requestPaint()
    onWidthChanged: canvas.requestPaint()

    Item {
        id: chart
        width: parent.width
        height: Kirigami.Units.gridUnit * 13
        onHeightChanged: canvas.requestPaint()

        Canvas {
            id: canvas
            anchors.fill: parent
            onPaint: {
                const ctx = getContext("2d")
                ctx.reset()
                const text = Kirigami.Theme.textColor
                const hl = Kirigami.Theme.highlightColor
                const bad = Kirigami.Theme.negativeTextColor
                ctx.font = Math.round(Kirigami.Theme.smallFont.pixelSize || 11) + "px sans-serif"
                // grid
                ctx.strokeStyle = Qt.rgba(text.r, text.g, text.b, 0.12)
                ctx.fillStyle = Qt.rgba(text.r, text.g, text.b, 0.6)
                ctx.lineWidth = 1
                for (let p = 0; p <= 100; p += 25) {
                    const y = Math.round(ed.py(p * 2.55)) + 0.5
                    ctx.beginPath(); ctx.moveTo(ed.padL, y); ctx.lineTo(ed.padL + ed.plotW, y); ctx.stroke()
                    ctx.textAlign = "right"; ctx.textBaseline = "middle"
                    ctx.fillText(p + "%", ed.padL - 6, y)
                }
                for (let t = ed.tMin; t <= ed.tMax; t += 15) {
                    const x = Math.round(ed.px(t)) + 0.5
                    ctx.beginPath(); ctx.moveTo(x, ed.padT); ctx.lineTo(x, ed.padT + ed.plotH); ctx.stroke()
                    ctx.textAlign = "center"; ctx.textBaseline = "top"
                    ctx.fillText(t + "°", x, ed.padT + ed.plotH + 4)
                }
                // hot zone, and the speeds it doesn't allow there
                ctx.fillStyle = Qt.rgba(bad.r, bad.g, bad.b, 0.07)
                ctx.fillRect(ed.px(ed.hotC), ed.padT, ed.px(ed.tMax) - ed.px(ed.hotC), ed.plotH)
                ctx.fillStyle = Qt.rgba(bad.r, bad.g, bad.b, 0.16)
                ctx.fillRect(ed.px(ed.hotC), ed.py(ed.hotMinPwm), ed.px(ed.tMax) - ed.px(ed.hotC), ed.padT + ed.plotH - ed.py(ed.hotMinPwm))
                if (!ed.valid) return
                // curve: flat before the first point and after the last
                ctx.beginPath()
                ctx.moveTo(ed.padL, ed.py(ed.shown[0][1]))
                for (const pt of ed.shown) ctx.lineTo(ed.px(pt[0]), ed.py(pt[1]))
                ctx.lineTo(ed.padL + ed.plotW, ed.py(ed.shown[7][1]))
                ctx.strokeStyle = hl
                ctx.lineWidth = 2
                ctx.stroke()
                ctx.lineTo(ed.padL + ed.plotW, ed.padT + ed.plotH)
                ctx.lineTo(ed.padL, ed.padT + ed.plotH)
                ctx.closePath()
                ctx.fillStyle = Qt.rgba(hl.r, hl.g, hl.b, 0.15)
                ctx.fill()
                // current temperature
                if (ed.currentTemp >= ed.tMin && ed.currentTemp <= ed.tMax) {
                    const x = Math.round(ed.px(ed.currentTemp)) + 0.5
                    ctx.setLineDash([4, 3])
                    ctx.strokeStyle = Kirigami.Theme.neutralTextColor
                    ctx.lineWidth = 1.5
                    ctx.beginPath(); ctx.moveTo(x, ed.padT); ctx.lineTo(x, ed.padT + ed.plotH); ctx.stroke()
                    ctx.setLineDash([])
                }
            }
        }

        // Clicking the empty chart clears the selection.
        MouseArea {
            anchors.fill: parent
            enabled: ed.editable
            onPressed: { ed.forceActiveFocus(); ed.selected = -1 }
        }

        Repeater {
            model: ed.valid ? 8 : 0
            delegate: Rectangle {
                id: handle
                required property int index
                readonly property var pt: ed.shown[index] || [0, 0]
                readonly property bool isSelected: ed.selected === index
                z: drag.pressed || isSelected ? 2 : 1
                width: Kirigami.Units.gridUnit * (isSelected ? 0.95 : 0.8)
                height: width
                radius: width / 2
                x: ed.px(pt[0]) - width / 2
                y: ed.py(pt[1]) - height / 2
                color: drag.pressed || isSelected ? Kirigami.Theme.highlightColor : Kirigami.Theme.backgroundColor
                border.color: Kirigami.Theme.highlightColor
                border.width: 2

                QQC2.ToolTip.visible: drag.pressed || drag.containsMouse
                QQC2.ToolTip.text: pt[0] + " °C → " + ed.pct(pt[1]) + " %"

                MouseArea {
                    id: drag
                    anchors.fill: parent
                    anchors.margins: -Kirigami.Units.smallSpacing * 2
                    enabled: ed.editable
                    hoverEnabled: true
                    // The page scrolls on vertical drags; without this it takes the drag
                    // over halfway and the point jumps back.
                    preventStealing: true
                    cursorShape: enabled ? (pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor) : Qt.ArrowCursor
                    property var base: null
                    property real grabX: 0
                    property real grabY: 0
                    property bool moved: false
                    onPressed: mouse => {
                        const p = mapToItem(ed, mouse.x, mouse.y)
                        base = ed.shown.map(a => a.slice())
                        grabX = p.x - ed.px(handle.pt[0])
                        grabY = p.y - ed.py(handle.pt[1])
                        moved = false
                        ed.selected = handle.index
                        ed.forceActiveFocus()
                    }
                    onPositionChanged: mouse => {
                        if (!pressed || !base) return
                        const p = mapToItem(ed, mouse.x, mouse.y)
                        const t = ed.tAt(p.x - grabX)
                        const percent = ed.pAt(p.y - grabY) / 2.55
                        const next = ed.moved(base, handle.index, t, percent)
                        if (JSON.stringify(next) !== JSON.stringify(ed.shown)) {
                            moved = moved || JSON.stringify(next) !== JSON.stringify(base)
                            ed.dragPoints = next
                        }
                    }
                    onReleased: {
                        if (moved && ed.dragPoints) ed.edited(ed.dragPoints)
                        ed.dragPoints = null
                        base = null
                    }
                    onCanceled: {
                        // Keep what the drag reached rather than snapping back.
                        if (moved && ed.dragPoints) ed.edited(ed.dragPoints)
                        ed.dragPoints = null
                        base = null
                    }
                }
            }
        }
    }

    RowLayout {
        id: fields
        anchors.top: chart.bottom
        anchors.topMargin: Kirigami.Units.smallSpacing
        width: parent.width
        spacing: Kirigami.Units.smallSpacing
        visible: ed.editable && ed.valid && ed.selected >= 0
        readonly property var pt: ed.selected >= 0 && ed.valid ? ed.shown[ed.selected] : [0, 0]

        QQC2.ToolButton {
            icon.name: "go-previous"
            enabled: ed.selected > 0
            onClicked: ed.selected -= 1
            QQC2.ToolTip.text: "Previous point"
            QQC2.ToolTip.visible: hovered
        }
        QQC2.Label { text: "Point " + (ed.selected + 1) + (ed.width > Kirigami.Units.gridUnit * 26 ? " of 8:" : ":") }
        QQC2.SpinBox {
            id: tempBox
            from: ed.valid && ed.selected >= 0 ? ed.tLow(ed.shown, ed.selected) : ed.tMin
            to: ed.valid && ed.selected >= 0 ? ed.tHigh(ed.shown, ed.selected) : ed.tMax
            value: fields.pt[0]
            editable: true
            textFromValue: v => v + " °C"
            valueFromText: s => parseInt(s)
            onValueModified: ed.set(ed.selected, value, ed.pct(fields.pt[1]))
        }
        QQC2.Label { text: "→"; visible: ed.width > Kirigami.Units.gridUnit * 26 }
        QQC2.SpinBox {
            id: pctBox
            from: ed.selected >= 0 ? ed.floorPct(ed.selected, fields.pt[0]) : 0
            to: 100
            value: ed.pct(fields.pt[1])
            editable: true
            textFromValue: v => v + " %"
            valueFromText: s => parseInt(s)
            onValueModified: ed.set(ed.selected, fields.pt[0], value)
        }
        QQC2.ToolButton {
            icon.name: "go-next"
            enabled: ed.selected < 7
            onClicked: ed.selected += 1
            QQC2.ToolTip.text: "Next point"
            QQC2.ToolTip.visible: hovered
        }
        Item { Layout.fillWidth: true }
    }
}
