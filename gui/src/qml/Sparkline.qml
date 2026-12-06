import QtQuick
import org.kde.kirigami as Kirigami

// A small filled line chart of recent values (power draw).
Canvas {
    id: chart
    property var values: []
    property color color: Kirigami.Theme.highlightColor
    implicitHeight: Kirigami.Units.gridUnit * 3

    onValuesChanged: requestPaint()
    onWidthChanged: requestPaint()

    onPaint: {
        const ctx = getContext("2d")
        ctx.reset()
        const v = values
        if (!v || v.length < 2)
            return
        const max = Math.max(10, ...v) * 1.2 // at least 10 W so normal idle reads as a line
        const step = width / (v.length - 1)
        const y = val => height - (val / max) * height
        ctx.beginPath()
        ctx.moveTo(0, y(v[0]))
        for (let i = 1; i < v.length; ++i)
            ctx.lineTo(i * step, y(v[i]))
        ctx.lineWidth = 2
        ctx.strokeStyle = chart.color
        ctx.stroke()
        ctx.lineTo(width, height)
        ctx.lineTo(0, height)
        ctx.closePath()
        ctx.fillStyle = Qt.rgba(chart.color.r, chart.color.g, chart.color.b, 0.18)
        ctx.fill()
    }
}
