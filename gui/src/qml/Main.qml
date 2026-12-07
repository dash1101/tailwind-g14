import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import TailwindBackend

Kirigami.ApplicationWindow {
    id: root
    title: "Tailwind G14"
    visible: false // shown from C++ (stays hidden with --background)
    width: Kirigami.Units.gridUnit * 30
    height: Kirigami.Units.gridUnit * 42
    minimumWidth: Kirigami.Units.gridUnit * 22
    minimumHeight: Kirigami.Units.gridUnit * 24

    property int tab: 0
    // Unapplied Performance edits, kept while the page is swapped out for another tab.
    property var perfDraft: null
    readonly property var pages: [overviewPage, graphicsPage, performancePage, systemPage]
    onTabChanged: pageStack.replace(pages[tab])
    pageStack.initialPage: overviewPage
    pageStack.globalToolBar.style: Kirigami.ApplicationHeaderStyle.None
    // One page at a time (the tabs replace it): no sideways touchpad scrolling of the page row.
    pageStack.interactive: false

    // Poll only while the window is shown.
    Binding {
        target: Backend
        property: "active"
        value: root.visible
    }

    // Pages scroll only up and down. Kirigami sizes a page's scroll area to its content's
    // natural width, and the desktop style's wheel handler scrolls sideways whenever that is
    // wider than the window (even on a vertical-only page); pin it to the window width.
    Connections {
        target: root.pageStack
        function onCurrentItemChanged() {
            const p = root.pageStack.currentItem
            Qt.callLater(() => {
                if (p && p.flickable) p.flickable.contentWidth = Qt.binding(() => p.flickable.width)
            })
        }
    }

    Connections {
        target: Backend
        function onError(message) {
            root.showPassiveNotification(message, "long")
        }
    }

    Shortcut {
        sequence: "Esc"
        onActivated: root.close()
    }
    Shortcut {
        sequences: [StandardKey.Refresh]
        onActivated: Backend.refresh()
    }

    footer: Kirigami.NavigationTabBar {
        actions: [
            Kirigami.Action {
                text: "Overview"
                icon.name: "speedometer"
                checked: root.tab === 0
                onTriggered: root.tab = 0
            },
            Kirigami.Action {
                text: "Graphics"
                icon.name: "video-display"
                checked: root.tab === 1
                onTriggered: root.tab = 1
            },
            Kirigami.Action {
                text: "Performance"
                icon.name: "temperature-normal"
                checked: root.tab === 2
                onTriggered: root.tab = 2
            },
            Kirigami.Action {
                text: "System"
                icon.name: "computer-laptop"
                checked: root.tab === 3
                onTriggered: root.tab = 3
            }
        ]
    }

    Component { id: overviewPage; OverviewPage {} }
    Component { id: graphicsPage; GraphicsPage {} }
    Component { id: performancePage; PerformancePage { store: root } }
    Component { id: systemPage; SystemPage {} }
}
