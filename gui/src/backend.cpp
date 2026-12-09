#include "backend.h"

#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusMetaType>
#include <QDBusVariant>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <cmath>

using namespace Qt::StringLiterals;

namespace
{
const QString G14_SVC = u"io.github.dash1101.TailwindG14.Daemon"_s, G14_PATH = u"/io/github/dash1101/TailwindG14/Daemon"_s, G14_IF = u"io.github.dash1101.TailwindG14.Daemon1"_s;
const QString PPD_SVC = u"org.freedesktop.UPower.PowerProfiles"_s, PPD_PATH = u"/org/freedesktop/UPower/PowerProfiles"_s;
const QString KBD_SVC = u"org.freedesktop.UPower"_s, KBD_PATH = u"/org/freedesktop/UPower/KbdBacklight"_s,
              KBD_IF = u"org.freedesktop.UPower.KbdBacklight"_s;
const QString SES_SVC = u"io.github.dash1101.TailwindG14.Tray"_s, SES_PATH = u"/io/github/dash1101/TailwindG14/Tray"_s, SES_IF = u"io.github.dash1101.TailwindG14.Tray1"_s;
const QString PROPS = u"org.freedesktop.DBus.Properties"_s;
constexpr int HISTORY = 150; // 5 minutes at one sample per 2 s

QDBusMessage g14(const QString &method)
{
    return QDBusMessage::createMethodCall(G14_SVC, G14_PATH, G14_IF, method);
}
} // namespace

Backend::Backend(QObject *parent)
    : QObject(parent)
{
    m_timer.setInterval(2000);
    connect(&m_timer, &QTimer::timeout, this, &Backend::poll);
    auto sys = QDBusConnection::systemBus();
    sys.connect(G14_SVC, G14_PATH, G14_IF, u"Changed"_s, this, SLOT(onDaemonChanged()));
    sys.connect(PPD_SVC, PPD_PATH, PROPS, u"PropertiesChanged"_s, this, SLOT(onDaemonChanged()));
    sys.connect(KBD_SVC, KBD_PATH, KBD_IF, u"BrightnessChanged"_s, this, SLOT(onDaemonChanged()));
    QDBusConnection::sessionBus().connect(SES_SVC, SES_PATH, SES_IF, u"Changed"_s, this, SLOT(onDaemonChanged()));
    refresh();
}

void Backend::setActive(bool on)
{
    if (on == m_timer.isActive())
        return;
    if (on) {
        m_timer.start();
        poll();
    } else {
        m_timer.stop();
    }
    Q_EMIT activeChanged();
}

void Backend::onDaemonChanged()
{
    refresh();
}

void Backend::call(const QDBusMessage &msg, bool system, Done onOk, Fail onErr, int timeoutMs)
{
    auto bus = system ? QDBusConnection::systemBus() : QDBusConnection::sessionBus();
    auto *w = new QDBusPendingCallWatcher(bus.asyncCall(msg, timeoutMs), this);
    connect(w, &QDBusPendingCallWatcher::finished, this, [this, w, onOk, onErr] {
        w->deleteLater();
        const QDBusMessage r = w->reply();
        if (r.type() == QDBusMessage::ErrorMessage) {
            if (onErr)
                onErr(r.errorMessage());
            else
                Q_EMIT error(r.errorMessage());
        } else if (onOk) {
            onOk(r);
        }
    });
}

// Timer tick: only tailwind-g14d status (battery, GPU state, sensors). Everything else changes
// through signals.
void Backend::poll()
{
    if (m_inFlight > 0)
        return; // previous poll still running
    ++m_inFlight;
    call(
        g14(u"GetStatus"_s), true,
        [this](const QDBusMessage &r) {
            --m_inFlight;
            m_daemonAvailable = true;
            parseStatus(r.arguments().value(0).toString());
        },
        [this](const QString &) {
            --m_inFlight;
            if (m_daemonAvailable) {
                m_daemonAvailable = false;
                Q_EMIT changed();
            }
        });
}

void Backend::refresh()
{
    poll();
    refreshFace();
    auto get = QDBusMessage::createMethodCall(PPD_SVC, PPD_PATH, PROPS, u"Get"_s);
    get << PPD_SVC << u"ActiveProfile"_s;
    call(get, true, [this](const QDBusMessage &r) {
        m_ppdProfile = r.arguments().value(0).value<QDBusVariant>().variant().toString();
        m_profile = m_customActive ? u"custom"_s : m_ppdProfile;
        Q_EMIT changed();
    }, [](const QString &) {});
    call(QDBusMessage::createMethodCall(KBD_SVC, KBD_PATH, KBD_IF, u"GetMaxBrightness"_s), true, [this](const QDBusMessage &r) {
        m_kbdMax = r.arguments().value(0).toInt();
        Q_EMIT changed();
    }, [](const QString &) {});
    call(QDBusMessage::createMethodCall(KBD_SVC, KBD_PATH, KBD_IF, u"GetBrightness"_s), true, [this](const QDBusMessage &r) {
        m_kbdLevel = r.arguments().value(0).toInt();
        Q_EMIT changed();
    }, [](const QString &) {});
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"GetSound"_s), false, [this](const QDBusMessage &r) {
        const auto a = r.arguments();
        auto list = [](const QVariant &v) {
            QVariantList out;
            for (double d : qdbus_cast<QList<double>>(v))
                out << d;
            return out;
        };
        m_soundAvailable = true;
        m_soundProfile = a.value(0).toString();
        m_soundCustom = list(a.value(1));
        m_soundHeadphones = a.value(2).toBool();
        m_onHeadphones = a.value(3).toBool();
        m_soundBands = list(a.value(4));
        Q_EMIT changed();
    }, [this](const QString &) {
        m_soundAvailable = false;
        Q_EMIT changed();
    });
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"GetGestures"_s), false, [this](const QDBusMessage &r) {
        const auto a = r.arguments();
        m_gestureStep = int(a.value(0).toUInt());
        m_gestureSwipe = a.value(1).toBool();
        m_gestureTap = a.value(2).toBool();
        Q_EMIT changed();
    }, [](const QString &) {});
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"GetGestureSpeed"_s), false, [this](const QDBusMessage &r) {
        m_gestureSpeed = int(r.arguments().value(0).toUInt());
        Q_EMIT changed();
    }, [](const QString &) {});
    call(
        QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"GetRefresh"_s), false,
        [this](const QDBusMessage &r) {
            const auto a = r.arguments();
            m_refreshHz = int(a.value(0).toUInt());
            m_refreshRates.clear();
            for (uint hz : qdbus_cast<QList<uint>>(a.value(1)))
                m_refreshRates.append(int(hz));
            m_autoRefresh = a.value(2).toBool();
            m_vrrPolicy = a.value(3).toString();
            m_refreshAvailable = !m_refreshRates.isEmpty();
            Q_EMIT changed();
        },
        [this](const QString &) {
            m_refreshAvailable = false;
            Q_EMIT changed();
        });
}

void Backend::parseStatus(const QString &json)
{
    const QJsonObject s = QJsonDocument::fromJson(json.toUtf8()).object();
    const QJsonObject settings = s[u"settings"].toObject();
    const QJsonObject hw = s[u"hw"].toObject();

    m_gpuMode = settings[u"gpu_mode"].toString();
    m_customActive = settings[u"custom_active"].toBool();
    m_lowPowerLimits = s[u"low_power_limits"].toBool();
    m_aura = settings[u"aura"].toObject().toVariantMap();
    m_hibernateAfter = settings[u"hibernate_after_min"].toInt();
    m_hibernateOnAc = settings[u"hibernate_on_ac"].toBool();
    m_hibernateConfigured = s[u"hibernate_configured"].toBool();
    m_hibernateLocked = s[u"hibernate_locked"].toBool();
    m_shutdownAfter = settings[u"shutdown_after_min"].toInt();
    const QJsonValue sb = s[u"secure_boot"];
    const auto modeName = [](bool validation) { return validation ? u"game"_s : u"hibernation"_s; };
    if (!sb.isObject()) {
        m_bootMode.clear();
        m_bootModePending.clear();
    } else {
        const QJsonObject o = sb.toObject();
        m_bootMode = !o[u"firmware"].toBool() ? u"off"_s : modeName(o[u"validation"].toBool());
        m_bootModePending = o[u"pending"].isBool() ? modeName(o[u"pending"].toBool()) : QString();
    }
    m_notices.clear();
    for (const auto &n : s[u"notices"].toArray())
        m_notices << n.toString();
    m_hibernateBlockers.clear();
    for (const auto &b : s[u"hibernate_blockers"].toArray())
        if (!m_hibernateBlockers.contains(b.toString()))
            m_hibernateBlockers << b.toString();
    m_custom = settings[u"custom"].toObject().toVariantMap();
    if (m_customActive)
        m_profile = u"custom"_s;
    else if (!m_ppdProfile.isEmpty())
        m_profile = m_ppdProfile;
    m_platformProfile = hw[u"profile"].toString();
    m_fanCurves = hw[u"fans"].toArray().toVariantList();
    m_limitRanges.clear();
    {
        const QJsonObject lim = hw[u"limits"].toObject();
        for (const char *k : {"pl1", "pl2", "pl3", "nv_temp_target"}) {
            const QJsonObject a = lim[QLatin1String(k)].toObject();
            if (a.isEmpty())
                continue;
            m_limitRanges.insert(QString::fromLatin1(k),
                                 QVariantMap{{u"current"_s, a[u"current"].toString().toInt()},
                                             {u"default"_s, a[u"default"].toString().toInt()},
                                             {u"min"_s, a[u"min"].toInt()},
                                             {u"max"_s, a[u"max"].toInt()}});
        }
    }
    m_ecoOnBattery = settings[u"eco_on_battery"].toBool();
    m_overdriveAc = settings[u"overdrive_on_ac"].toBool(true);
    m_overdriveBattery = settings[u"overdrive_on_battery"].toBool();
    m_gpuLocked = s[u"gpu_locked"].toBool();
    m_gpuLockEffective = s[u"gpu_lock_effective"].toBool(true);
    m_gpuPending = s[u"gpu_pending_reboot"].toString();
    m_gpuApps.clear();
    for (const auto &u : s[u"gpu_users"].toArray()) {
        const auto o = u.toObject();
        if (o[u"uid"].toInt() != 0 && !m_gpuApps.contains(o[u"name"].toString()))
            m_gpuApps << o[u"name"].toString();
    }

    m_onAc = hw[u"on_ac"].toBool();
    const QJsonObject b = hw[u"battery"].toObject();
    m_batteryPercent = b[u"capacity_pct"].toInt();
    m_batteryStatus = b[u"status"].toString();
    m_watts = b[u"power_w"].toDouble();
    m_energyWh = b[u"energy_wh"].toDouble();
    m_energyFullWh = b[u"energy_full_wh"].toDouble();
    m_energyDesignWh = b[u"energy_design_wh"].toDouble();
    m_chargeLimit = b[u"charge_limit_pct"].toInt(100);
    m_batteryV = b[u"voltage_v"].toDouble();
    m_batteryCycles = b[u"cycles"].toInt();
    m_packageW = s[u"package_w"].isDouble() ? s[u"package_w"].toDouble() : -1;
    {
        const QJsonObject c = hw[u"charger"].toObject();
        m_chargerKind = c[u"kind"].toString();
        if (m_chargerKind == u"USB-C" && c[u"protocol"].toString().startsWith(u"PD"))
            m_chargerKind = u"USB-C Power Delivery"_s;
        m_chargerAmps = c[u"current_a"].isDouble() ? c[u"current_a"].toDouble() : -1;
        m_chargerW = c[u"power_w"].isDouble() ? c[u"power_w"].toDouble() : -1;
    }
    m_hoursLeft = -1;
    if (m_watts > 0.5) {
        if (m_batteryStatus == u"Discharging")
            m_hoursLeft = m_energyWh / m_watts;
        else if (m_batteryStatus == u"Charging")
            m_hoursLeft = std::max(0.0, m_energyFullWh - m_energyWh) / m_watts;
    }
    m_wattsHistory.append(m_watts);
    while (m_wattsHistory.size() > HISTORY)
        m_wattsHistory.removeFirst();

    const QJsonObject cpu = hw[u"cpu"].toObject();
    m_epp = cpu[u"epp"].toString();
    m_boost = cpu[u"boost"].toBool();
    const QJsonObject lim = hw[u"limits"].toObject();
    QStringList parts;
    for (const char *k : {"pl1", "pl2", "pl3"}) {
        const auto v = lim[QLatin1String(k)].toObject()[u"current"].toString();
        if (!v.isEmpty())
            parts << u"%1 %2 W"_s.arg(QString::fromLatin1(k).toUpper(), v);
    }
    m_limits = parts.join(u" · "_s);

    const QJsonObject g = hw[u"dgpu"].toObject();
    if (g[u"pci"].isNull() || g[u"pci"].isUndefined())
        m_gpuState = u"off"_s;
    else
        m_gpuState = g[u"runtime_status"].toString() == u"suspended" ? u"asleep"_s : u"active"_s;
    m_gpuRtd3 = g[u"rtd3"].toString();
    m_gpuMux = g[u"mux"].toString();

    const QJsonObject t = hw[u"thermal"].toObject();
    m_cpuTemp = t[u"cpu_c"].toDouble();
    m_igpuTemp = t[u"igpu_c"].toDouble();
    m_fans.clear();
    for (const auto &f : t[u"fans"].toArray())
        m_fans.append(f.toObject()[u"rpm"].toInt());

    Q_EMIT changed();
}

void Backend::setProfile(const QString &profile)
{
    // Through tailwind-g14d, which also handles Custom (fan curves + limits) and ending it.
    static const QHash<QString, QString> platform{{u"power-saver"_s, u"quiet"_s},
                                                  {u"balanced"_s, u"balanced"_s},
                                                  {u"performance"_s, u"performance"_s},
                                                  {u"custom"_s, u"custom"_s}};
    if (m_daemonAvailable && platform.contains(profile)) {
        m_profile = profile;
        Q_EMIT changed();
        call(g14(u"SetProfile"_s) << platform.value(profile), true, [this](const QDBusMessage &) { refresh(); },
             [this](const QString &e) {
                 Q_EMIT error(e);
                 refresh();
             });
        return;
    }
    auto set = QDBusMessage::createMethodCall(PPD_SVC, PPD_PATH, PROPS, u"Set"_s);
    set << PPD_SVC << u"ActiveProfile"_s << QVariant::fromValue(QDBusVariant(profile));
    m_profile = profile; // optimistic; corrected by the next refresh
    Q_EMIT changed();
    call(set, true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setCustomProfile(const QVariantMap &profile, bool activate)
{
    const QString json = QString::fromUtf8(QJsonDocument(QJsonObject::fromVariantMap(profile)).toJson(QJsonDocument::Compact));
    call(g14(u"SetCustomProfile"_s) << json, true, [this, activate](const QDBusMessage &) {
        if (activate && !m_customActive)
            setProfile(u"custom"_s);
        else
            refresh();
    });
}

void Backend::setAura(const QVariantMap &effect)
{
    m_aura = effect; // optimistic
    Q_EMIT changed();
    const QString json = QString::fromUtf8(QJsonDocument(QJsonObject::fromVariantMap(effect)).toJson(QJsonDocument::Compact));
    call(g14(u"SetAura"_s) << json, true, [this](const QDBusMessage &) { refresh(); });
}

QString Backend::gpuPendingText() const
{
    if (m_gpuPending == u"integrated")
        return u"The NVIDIA GPU powers fully off when you restart."_s;
    if (m_gpuPending == u"ultimate")
        return u"After a restart the NVIDIA GPU drives the screen and every app uses it. Battery life will be much shorter."_s;
    if (m_gpuPending.isEmpty())
        return {};
    return m_gpuMux == u"dgpu" ? u"The Radeon takes the screen back when you restart."_s : u"The NVIDIA GPU turns back on when you restart."_s;
}

void Backend::setHibernate(int afterMinutes, bool onAc)
{
    m_hibernateAfter = afterMinutes;
    m_hibernateOnAc = onAc;
    Q_EMIT changed();
    call(g14(u"SetHibernate"_s) << uint(afterMinutes) << onAc, true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setShutdownAfter(int afterMinutes)
{
    m_shutdownAfter = afterMinutes;
    Q_EMIT changed();
    call(g14(u"SetShutdownAfter"_s) << uint(afterMinutes), true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setBootMode(const QString &mode)
{
    m_bootModeBusy = true;
    Q_EMIT changed();
    // asks for the admin password: allow time to type it
    call(
        g14(u"SetSecureBootMode"_s) << mode, true,
        [this](const QDBusMessage &) {
            m_bootModeBusy = false;
            refresh();
        },
        [this](const QString &e) {
            m_bootModeBusy = false;
            Q_EMIT changed();
            if (!e.contains(u"not authorized"_s))
                Q_EMIT error(e);
        },
        180000);
}

void Backend::setSound(const QString &profile, const QVariantList &custom, bool headphones)
{
    QList<double> gains;
    for (const auto &v : custom)
        gains << v.toDouble();
    m_soundProfile = profile;
    m_soundCustom = custom;
    if (profile == u"custom")
        m_soundBands = custom;
    m_soundHeadphones = headphones;
    Q_EMIT changed();
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetSound"_s) << profile << QVariant::fromValue(gains) << headphones, false,
         [this](const QDBusMessage &) { QTimer::singleShot(300, this, &Backend::refresh); });
}

void Backend::refreshFace()
{
    call(g14(u"GetFace"_s), true, [this](const QDBusMessage &r) {
        m_face = QJsonDocument::fromJson(r.arguments().value(0).toString().toUtf8()).object().toVariantMap();
        Q_EMIT changed();
    }, [](const QString &) {});
}

// Face unlock changes ask for admin authentication (polkit), so allow time for typing it.
constexpr int FACE_TIMEOUT = 180000;

void Backend::setFaceOptions(bool enabled, double certainty, bool saveFailed)
{
    call(g14(u"SetFaceOptions"_s) << enabled << certainty << saveFailed, true, [this](const QDBusMessage &) { refreshFace(); },
         [this](const QString &e) { Q_EMIT error(e); refreshFace(); }, FACE_TIMEOUT);
}

void Backend::setFacePlace(const QString &place, bool enabled)
{
    call(g14(u"SetFacePlace"_s) << place << enabled, true, [this](const QDBusMessage &) { refreshFace(); },
         [this](const QString &e) { Q_EMIT error(e); refreshFace(); }, FACE_TIMEOUT);
}

void Backend::addFace(const QString &label)
{
    m_faceBusy = true;
    Q_EMIT changed();
    call(g14(u"AddFace"_s) << label, true,
         [this](const QDBusMessage &r) {
             m_faceBusy = false;
             Q_EMIT error(u"Face added: "_s + r.arguments().value(0).toString());
             refreshFace();
         },
         [this](const QString &e) {
             m_faceBusy = false;
             Q_EMIT error(e);
             refreshFace();
         },
         FACE_TIMEOUT);
}

void Backend::removeFace(int id)
{
    call(g14(u"RemoveFace"_s) << uint(id), true, [this](const QDBusMessage &) { refreshFace(); },
         [this](const QString &e) { Q_EMIT error(e); refreshFace(); }, FACE_TIMEOUT);
}

void Backend::setGestures(int step, bool swipe, bool tap)
{
    m_gestureStep = step;
    m_gestureSwipe = swipe;
    m_gestureTap = tap;
    Q_EMIT changed();
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetGestures"_s) << uint(step) << swipe << tap, false);
}

void Backend::setGestureSpeed(int speed)
{
    m_gestureSpeed = speed;
    Q_EMIT changed();
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetGestureSpeed"_s) << uint(speed), false);
}

void Backend::setGpuMode(const QString &mode)
{
    call(g14(u"SetGpuMode"_s) << mode, true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setEcoOnBattery(bool on)
{
    call(g14(u"SetEcoOnBattery"_s) << on, true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setOverdrive(bool onAc, bool onBattery)
{
    call(g14(u"SetPanelOverdrive"_s) << onAc << onBattery, true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setChargeLimit(int percent)
{
    call(g14(u"SetChargeLimit"_s) << QVariant::fromValue(uchar(percent)), true, [this](const QDBusMessage &) { refresh(); });
}

void Backend::setKbd(int level)
{
    m_kbdLevel = level;
    Q_EMIT changed();
    call(QDBusMessage::createMethodCall(KBD_SVC, KBD_PATH, KBD_IF, u"SetBrightness"_s) << level, true);
}

void Backend::setRefreshRate(int hz)
{
    m_refreshHz = hz;
    Q_EMIT changed();
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetRefreshRate"_s) << uint(hz), false, [this](const QDBusMessage &) {
        QTimer::singleShot(1500, this, &Backend::refresh); // the mode switch takes a moment
    });
}

void Backend::setAutoRefresh(bool on)
{
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetAutoRefresh"_s) << on, false, [this](const QDBusMessage &) {
        QTimer::singleShot(1500, this, &Backend::refresh);
    });
}

void Backend::setVrr(const QString &policy)
{
    call(QDBusMessage::createMethodCall(SES_SVC, SES_PATH, SES_IF, u"SetVrr"_s) << policy, false, [this](const QDBusMessage &) { refresh(); });
}

void Backend::restart()
{
    call(QDBusMessage::createMethodCall(u"org.kde.LogoutPrompt"_s, u"/LogoutPrompt"_s, u"org.kde.LogoutPrompt"_s, u"promptReboot"_s), false);
}
