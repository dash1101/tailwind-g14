import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

// A titled group of controls.
ColumnLayout {
    id: section
    property string title
    property string subtitle
    default property alias content: body.data

    Layout.fillWidth: true
    spacing: Kirigami.Units.smallSpacing

    Kirigami.Heading {
        text: section.title
        level: 4
        Layout.fillWidth: true
    }
    QQC2.Label {
        visible: section.subtitle !== ""
        text: section.subtitle
        wrapMode: Text.Wrap
        opacity: 0.7
        font: Kirigami.Theme.smallFont
        Layout.fillWidth: true
    }
    ColumnLayout {
        id: body
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
    }
    Kirigami.Separator {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.largeSpacing
        visible: !section.last
    }
    property bool last: false
}
