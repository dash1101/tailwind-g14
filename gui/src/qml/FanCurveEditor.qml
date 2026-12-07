import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

// An 8-point fan curve with draggable points. points: [[temp °C, pwm 0-255] x 8].
// Dragging keeps the curve valid by the daemon's rules (tailwind-hw fans::validate):
// temperatures stay in order, speed never falls as temperature rises (neighbours are
// pushed along), at least 45 % from 85 °C and 60 % at the last point.
Item {
    id: ed
    // The curve to show (bound by the page; never assigned here, so switching fans,
    // Revert and saved changes always show up). A drag works on dragPoints and reports
    // the result through edited().
    property var points: []
    property var dragPoints: null
    readonly property var shown: dragPoints || points
    property real currentTemp: -1
    property bool editable: true
    signal edited(var points)

    readonly property int tMin: 30
    readonly property int tMax: 105
    readonly property int hotC: 85
    readonly property int hotMinPwm: 115
    readonly property int lastMinPwm: 153

    Layout.fillWidth: true
    implicitHeight: Kirigami.Units.gridUnit * 13

    readonly property real padL: Kirigami.Units.gridUnit * 2.2
    readonly property real padR: Kirigami.Units.gridUnit * 0.8
    readonly property real padT: Kirigami.Units.gridUnit * 0.6
    readonly property real padB: Kirigami.Units.gridUnit * 1.4
    readonly property real plotW: Math.max(1, width - padL - padR)
    readonly property real plotH: Math.max(1, height - padT - padB)

    function px(t) { return padL + (t - tMin) / (tMax - tMin) * plotW }
    function py(p) { return padT + (1 - p / 255) * plotH }
    function tAt(x) { return tMin + (x - padL) / plotW * (tMax - tMin) }
    function pAt(y) { return (1 - (y - padT) / plotH) * 255 }
    function pct(p) { return Math.round(p / 2.55) }

    function move(i, t, p) {
        let pts = shown.map(a => a.slice())
        const n = pts.length
        const lo = i > 0 ? pts[i - 1][0] + 1 : tMin
        const hi = i < n - 1 ? pts[i + 1][0] - 1 : tMax
        t = Math.round(Math.max(lo, Math.min(hi, t)))
        let floor = 0
        if (t >= hotC) floor = hotMinPwm
        if (i === n - 1) floor = Math.max(floor, lastMinPwm)
        p = Math.round(Math.max(floor, Math.min(255, p)))
        pts[i] = [t, p]
        for (let j = i + 1; j < n; ++j) pts[j][1] = Math.max(pts[j][1], p)
        for (let j = i - 1; j >= 0; --j) pts[j][1] = Math.min(pts[j][1], p)
        dragPoints = pts
    }

    onShownChanged: canvas.requestPaint()
    onCurrentTempChanged: canvas.requestPaint()
    onWidthChanged: canvas.requestPaint()
    onHeightChanged: canvas.requestPaint()

    Canvas {
        id: canvas
        anchors.fill: parent
        onPaint: {
            const ctx = getContext("2d")
            ctx.reset()
            const text = Kirigami.Theme.textColor
            const hl = Kirigami.Theme.highlightColor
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
            for (let t = 30; t <= 105; t += 15) {
                const x = Math.round(ed.px(t)) + 0.5
                ctx.beginPath(); ctx.moveTo(x, ed.padT); ctx.lineTo(x, ed.padT + ed.plotH); ctx.stroke()
                ctx.textAlign = "center"; ctx.textBaseline = "top"
                ctx.fillText(t + "°", x, ed.padT + ed.plotH + 4)
            }
            // hot zone
            ctx.fillStyle = Qt.rgba(Kirigami.Theme.negativeTextColor.r, Kirigami.Theme.negativeTextColor.g, Kirigami.Theme.negativeTextColor.b, 0.07)
            ctx.fillRect(ed.px(ed.hotC), ed.padT, ed.px(ed.tMax) - ed.px(ed.hotC), ed.plotH)
            if (ed.shown.length !== 8) return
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

    Repeater {
        model: ed.shown.length === 8 ? 8 : 0
        delegate: Rectangle {
            id: handle
            required property int index
            readonly property var pt: ed.shown[index] || [0, 0]
            width: Kirigami.Units.gridUnit * 0.8
            height: width
            radius: width / 2
            x: ed.px(pt[0]) - width / 2
            y: ed.py(pt[1]) - height / 2
            color: drag.pressed ? Kirigami.Theme.highlightColor : Kirigami.Theme.backgroundColor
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
                cursorShape: enabled ? Qt.SizeAllCursor : Qt.ArrowCursor
                onPositionChanged: mouse => {
                    if (!pressed) return
                    const p = mapToItem(ed, mouse.x, mouse.y)
                    ed.move(handle.index, ed.tAt(p.x), ed.pAt(p.y))
                }
                onReleased: {
                    if (ed.dragPoints) ed.edited(ed.dragPoints)
                    ed.dragPoints = null
                }
                onCanceled: ed.dragPoints = null
            }
        }
    }
}
