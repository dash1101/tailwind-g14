// G14 touchpad gestures for KWin (Wayland).
//  - 3-finger swipe up/down: volume up/down, following the fingers (moving back reverses
//    it within the same swipe). The plugin only measures movement; the g14 tray applies
//    the volume (directly in PipeWire, so without the volume-key click) and shows the OSD.
//  - 3-finger tap: mute toggle. libinput reports that tap as a middle click; it is taken
//    over for touchpads only, so a mouse's middle button still works.
// All 3-finger swipes are taken (Plasma 6 uses 4 fingers for its own gestures).
// Settings: ~/.config/tailwind-g14rc [Gestures] SwipeVolume / TapMute / UnitsPerStep (written
// by the g14 tray from the control center, watched live). Off = the gesture passes through.
// UnitsPerStep is the finger travel per volume step: the tray scales it with the step size,
// so smaller steps come more often at the same speed.
// Built against the exact KWin version installed; rebuild after KWin upgrades.

#include <core/inputdevice.h>
#include <input.h>
#include <input_event.h>
#include <main.h>
#include <plugin.h>

#include <KConfigGroup>
#include <KConfigWatcher>
#include <KSharedConfig>
#include <QDBusConnection>
#include <QDBusMessage>
#include <memory>

using namespace KWin;

namespace
{
// Default swipe distance (KWin gesture units, roughly device pixels) per volume step.
constexpr qreal DefaultUnitsPerStep = 90;

void callTray(const QString &method, const QVariantList &args = {})
{
    auto msg = QDBusMessage::createMethodCall(QStringLiteral("io.github.dash1101.TailwindG14.Tray"), QStringLiteral("/io/github/dash1101/TailwindG14/Tray"),
                                              QStringLiteral("io.github.dash1101.TailwindG14.Tray1"), method);
    msg.setArguments(args);
    msg.setAutoStartService(false);
    QDBusConnection::sessionBus().send(msg); // fire and forget
}

class GestureFilter : public InputEventFilter
{
public:
    GestureFilter()
        : InputEventFilter(InputFilterOrder::ButtonRebind)
        , m_config(KSharedConfig::openConfig(QStringLiteral("tailwind-g14rc")))
        , m_watcher(KConfigWatcher::create(m_config))
    {
        load();
        QObject::connect(m_watcher.data(), &KConfigWatcher::configChanged, [this] {
            m_config->reparseConfiguration();
            load();
        });
    }

    bool swipeGestureBegin(int fingerCount, std::chrono::microseconds) override
    {
        m_active = m_swipe && fingerCount == 3;
        m_acc = 0;
        return m_active;
    }

    bool swipeGestureUpdate(const QPointF &delta, std::chrono::microseconds) override
    {
        if (!m_active) {
            return false;
        }
        m_acc += delta.y(); // up is negative
        int steps = 0;
        while (m_acc <= -m_unitsPerStep) {
            ++steps;
            m_acc += m_unitsPerStep;
        }
        while (m_acc >= m_unitsPerStep) {
            --steps;
            m_acc -= m_unitsPerStep;
        }
        if (steps != 0) {
            callTray(QStringLiteral("GestureVolume"), {steps});
        }
        return true;
    }

    bool swipeGestureEnd(std::chrono::microseconds) override
    {
        return finish();
    }

    bool swipeGestureCancelled(std::chrono::microseconds) override
    {
        return finish();
    }

    bool pointerButton(PointerButtonEvent *event) override
    {
        if (!m_tap || event->button != Qt::MiddleButton || !event->device || !event->device->isTouchpad()) {
            return false;
        }
        if (event->state == PointerButtonState::Pressed) {
            callTray(QStringLiteral("GestureMute"));
        }
        return true; // swallow both press and release
    }

private:
    void load()
    {
        const KConfigGroup g = m_config->group(QStringLiteral("Gestures"));
        m_swipe = g.readEntry("SwipeVolume", true);
        m_tap = g.readEntry("TapMute", true);
        m_unitsPerStep = qBound<qreal>(4, g.readEntry("UnitsPerStep", DefaultUnitsPerStep), 1000);
    }

    bool finish()
    {
        const bool was = m_active;
        m_active = false;
        m_acc = 0;
        return was;
    }

    KSharedConfigPtr m_config;
    KConfigWatcher::Ptr m_watcher;
    bool m_swipe = true;
    bool m_tap = true;
    qreal m_unitsPerStep = DefaultUnitsPerStep;
    bool m_active = false;
    qreal m_acc = 0;
};

class G14Gestures : public Plugin
{
public:
    G14Gestures()
    {
        if (kwinApp()->operationMode() != Application::OperationModeWayland || !input()) {
            return;
        }
        m_filter = std::make_unique<GestureFilter>();
        input()->installInputEventFilter(m_filter.get());
    }

    ~G14Gestures() override
    {
        if (m_filter && input()) {
            input()->uninstallInputEventFilter(m_filter.get());
        }
    }

private:
    std::unique_ptr<GestureFilter> m_filter;
};

class G14GesturesFactory : public PluginFactory
{
    Q_OBJECT
    Q_PLUGIN_METADATA(IID PluginFactory_iid FILE "metadata.json")
    Q_INTERFACES(KWin::PluginFactory)

public:
    std::unique_ptr<Plugin> create() const override
    {
        return std::make_unique<G14Gestures>();
    }
};
} // namespace

#include "main.moc"
