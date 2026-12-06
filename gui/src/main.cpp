// Tailwind G14: the control center. Single instance: launching it again (the ROG /
// Armoury Crate key does that) closes an open, focused window or brings it forward.

#include "backend.h"

#include <KDBusService>
#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QElapsedTimer>
#include <algorithm>
#include <cstdio>
#include <memory>
#include <QFileInfo>
#include <QLibraryInfo>
#include <QQuickStyle>
#include <QQuickWindow>

using namespace Qt::StringLiterals;

int main(int argc, char *argv[])
{
    QElapsedTimer startup;
    startup.start();
    QGuiApplication app(argc, argv);
    QCoreApplication::setOrganizationDomain(u"dash1101.github.io"_s);
    QCoreApplication::setApplicationName(u"TailwindG14"_s);
    QCoreApplication::setApplicationVersion(u"0.1.0"_s);
    QGuiApplication::setApplicationDisplayName(u"Tailwind G14"_s);
    QGuiApplication::setDesktopFileName(u"io.github.dash1101.TailwindG14"_s);
    QGuiApplication::setWindowIcon(QIcon::fromTheme(u"io.github.dash1101.TailwindG14"_s, QIcon::fromTheme(u"preferences-system"_s)));
    // KDE's style when installed (qqc2-desktop-style), Qt's Fusion elsewhere.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        const bool kdeStyle = QFileInfo::exists(QLibraryInfo::path(QLibraryInfo::QmlImportsPath) + u"/org/kde/desktop/qmldir"_s);
        QQuickStyle::setStyle(kdeStyle ? u"org.kde.desktop"_s : u"Fusion"_s);
    }

    // Optional: --page overview|graphics|performance|system
    //           --background  load hidden (the tray preloads the app this way, so the ROG
    //                         key only has to show an existing window: instant)
    const QStringList args = app.arguments();
    auto pageOf = [](const QStringList &a) {
        const qsizetype pi = a.indexOf(u"--page"_s);
        return pi >= 0 ? QStringList{u"overview"_s, u"graphics"_s, u"performance"_s, u"system"_s}.indexOf(a.value(pi + 1)) : -1;
    };
    const int tab = std::max<int>(0, pageOf(args));
    const bool background = args.contains(u"--background"_s);
    // Closing the window hides it; the app stays loaded for the next key press.
    app.setQuitOnLastWindowClosed(false);

    KDBusService service(KDBusService::Unique); // exits here if already running

    Backend backend;
    qmlRegisterSingletonInstance("TailwindBackend", 1, 0, "Backend", &backend);

    QQmlApplicationEngine engine;
    engine.loadFromModule("TailwindG14", "Main");
    if (engine.rootObjects().isEmpty())
        return 1;
    auto *win = qobject_cast<QQuickWindow *>(engine.rootObjects().constFirst());
    if (tab > 0)
        win->setProperty("tab", tab);

    if (qEnvironmentVariableIsSet("TAILWIND_TIMING")) {
        fprintf(stderr, "startup: QML loaded after %lld ms\n", (long long)startup.elapsed());
        auto once = std::make_shared<QMetaObject::Connection>();
        *once = QObject::connect(win, &QQuickWindow::frameSwapped, win, [once, &startup] {
            fprintf(stderr, "startup: first frame after %lld ms\n", (long long)startup.elapsed());
            QObject::disconnect(*once);
        });
    }

    static QElapsedTimer shown;
    if (qEnvironmentVariableIsSet("TAILWIND_TIMING")) {
        QObject::connect(win, &QWindow::activeChanged, win, [win] {
            fprintf(stderr, "window %s\n", win->isActive() ? "focused" : "unfocused");
        });
        QObject::connect(win, &QWindow::visibleChanged, win, [](bool v) {
            fprintf(stderr, "window %s\n", v ? "shown" : "hidden");
        });
        QObject::connect(win, &QQuickWindow::frameSwapped, win, [] {
            if (shown.isValid()) {
                fprintf(stderr, "show: first frame after %lld ms\n", (long long)shown.elapsed());
                shown.invalidate();
            }
        });
    }
    auto present = [win] {
        shown.start();
        win->show();
        win->raise();
        win->requestActivate();
    };
    if (!background)
        present();

    // Another launch, or D-Bus activation (the ROG key, the tray): show, or hide if it's
    // already in front (second press closes it, like Armoury Crate). A second
    // --background launch (tray preload) changes nothing.
    QObject::connect(&service, &KDBusService::activateRequested, win, [win, present, pageOf](const QStringList &a, const QString &) {
        if (a.contains(u"--background"_s))
            return;
        const int page = pageOf(a);
        if (page >= 0)
            win->setProperty("tab", page);
        if (win->isVisible() && win->isActive() && page < 0) {
            win->close();
            return;
        }
        present();
    });
    return app.exec();
}
