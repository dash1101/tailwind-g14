// Tailwind G14: the control center. Single instance: launching it again (the ROG /
// Armoury Crate key does that) closes an open, focused window or brings it forward.

#include "backend.h"

#include <KDBusService>
#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QFileInfo>
#include <QLibraryInfo>
#include <QQuickStyle>
#include <QQuickWindow>

using namespace Qt::StringLiterals;

int main(int argc, char *argv[])
{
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
    const QStringList args = app.arguments();
    const qsizetype pi = args.indexOf(u"--page"_s);
    const int tab = pi >= 0 ? QStringList{u"overview"_s, u"graphics"_s, u"performance"_s, u"system"_s}.indexOf(args.value(pi + 1)) : 0;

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

    QObject::connect(&service, &KDBusService::activateRequested, win, [win] {
        if (win->isVisible() && win->isActive()) {
            win->close(); // second press of the key closes it, like Armoury Crate
            return;
        }
        win->show();
        win->raise();
        win->requestActivate();
    });
    return app.exec();
}
