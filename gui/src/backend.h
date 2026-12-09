#pragma once
// Backend: everything the QML UI shows or changes, gathered from
//  - tailwind-g14d            (system bus, io.github.dash1101.TailwindG14.Daemon: GPU modes, overdrive, charge limit, status)
//  - power-profiles-daemon (system bus: power profile, shared with KDE's battery applet)
//  - UPower           (system bus: keyboard backlight)
//  - tailwind-g14-tray         (session bus, io.github.dash1101.TailwindG14.Tray: panel refresh rate)
// All D-Bus calls are asynchronous so the window never stalls.

#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <functional>
#include <QObject>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>

class Backend : public QObject
{
    Q_OBJECT
    // availability
    Q_PROPERTY(bool daemonAvailable MEMBER m_daemonAvailable NOTIFY changed)
    Q_PROPERTY(bool refreshAvailable MEMBER m_refreshAvailable NOTIFY changed)
    // battery
    Q_PROPERTY(bool onAc MEMBER m_onAc NOTIFY changed)
    Q_PROPERTY(int batteryPercent MEMBER m_batteryPercent NOTIFY changed)
    Q_PROPERTY(QString batteryStatus MEMBER m_batteryStatus NOTIFY changed)
    Q_PROPERTY(double watts MEMBER m_watts NOTIFY changed)
    Q_PROPERTY(double hoursLeft MEMBER m_hoursLeft NOTIFY changed)
    Q_PROPERTY(double energyWh MEMBER m_energyWh NOTIFY changed)
    Q_PROPERTY(double energyFullWh MEMBER m_energyFullWh NOTIFY changed)
    Q_PROPERTY(double energyDesignWh MEMBER m_energyDesignWh NOTIFY changed)
    Q_PROPERTY(int chargeLimit MEMBER m_chargeLimit NOTIFY changed)
    Q_PROPERTY(QVariantList wattsHistory MEMBER m_wattsHistory NOTIFY changed)
    // breakdown: processor+graphics (RAPL, -1 unknown), charger, battery details
    Q_PROPERTY(double packageWatts MEMBER m_packageW NOTIFY changed)
    Q_PROPERTY(QString chargerKind MEMBER m_chargerKind NOTIFY changed)
    Q_PROPERTY(double chargerAmps MEMBER m_chargerAmps NOTIFY changed)
    Q_PROPERTY(double chargerWatts MEMBER m_chargerW NOTIFY changed)
    Q_PROPERTY(double batteryVolts MEMBER m_batteryV NOTIFY changed)
    Q_PROPERTY(int batteryCycles MEMBER m_batteryCycles NOTIFY changed)
    // performance
    Q_PROPERTY(QString profile MEMBER m_profile NOTIFY changed)
    Q_PROPERTY(QString epp MEMBER m_epp NOTIFY changed)
    Q_PROPERTY(bool boost MEMBER m_boost NOTIFY changed)
    Q_PROPERTY(QString limits MEMBER m_limits NOTIFY changed)
    Q_PROPERTY(double cpuTemp MEMBER m_cpuTemp NOTIFY changed)
    Q_PROPERTY(double igpuTemp MEMBER m_igpuTemp NOTIFY changed)
    Q_PROPERTY(QVariantList fans MEMBER m_fans NOTIFY changed)
    // custom profile: settings.custom as stored by tailwind-g14d ({base, pl1, pl2, pl3, nv_temp_target,
    // fan_cpu, fan_gpu}; unset values are null, curves are [[temp, pwm] x 8])
    Q_PROPERTY(bool customActive MEMBER m_customActive NOTIFY changed)
    Q_PROPERTY(QVariantMap custom MEMBER m_custom NOTIFY changed)
    // [{fan: "cpu"|"gpu", points: [[t, p] x 8], custom: bool}] as the firmware has them now
    Q_PROPERTY(QVariantList fanCurves MEMBER m_fanCurves NOTIFY changed)
    // {pl1|pl2|pl3|nv_temp_target: {current, default, min, max}} for the current profile and power source
    Q_PROPERTY(QVariantMap limitRanges MEMBER m_limitRanges NOTIFY changed)
    Q_PROPERTY(QString platformProfile MEMBER m_platformProfile NOTIFY changed)
    // power limits may go below the firmware minimum (RyzenAdj installed for tailwind-g14d)
    Q_PROPERTY(bool lowPowerLimits MEMBER m_lowPowerLimits NOTIFY changed)
    // notices from tailwind-g14-update-check (after updates)
    Q_PROPERTY(QStringList notices MEMBER m_notices NOTIFY changed)
    // face unlock (tailwind-g14d GetFace: {installed, enabled, lock, sudo, polkit, certainty, save_failed, models, ir_emitter})
    Q_PROPERTY(QVariantMap face MEMBER m_face NOTIFY changed)
    Q_PROPERTY(bool faceBusy MEMBER m_faceBusy NOTIFY changed)
    // gpu
    Q_PROPERTY(QString gpuMode MEMBER m_gpuMode NOTIFY changed)
    Q_PROPERTY(QString gpuState MEMBER m_gpuState NOTIFY changed)
    Q_PROPERTY(bool gpuLocked MEMBER m_gpuLocked NOTIFY changed)
    Q_PROPERTY(bool gpuLockEffective MEMBER m_gpuLockEffective NOTIFY changed)
    Q_PROPERTY(QString gpuPending MEMBER m_gpuPending NOTIFY changed)
    Q_PROPERTY(QStringList gpuApps MEMBER m_gpuApps NOTIFY changed)
    Q_PROPERTY(bool ecoOnBattery MEMBER m_ecoOnBattery NOTIFY changed)
    Q_PROPERTY(QString gpuRtd3 MEMBER m_gpuRtd3 NOTIFY changed)
    // "hybrid" or "dgpu" (Ultimate: the NVIDIA GPU drives the panel); empty if unknown
    Q_PROPERTY(QString gpuMux MEMBER m_gpuMux NOTIFY changed)
    // what the pending restart will do, in words (empty: nothing pending)
    Q_PROPERTY(QString gpuPendingText READ gpuPendingText NOTIFY changed)
    // display / keyboard
    Q_PROPERTY(int refreshHz MEMBER m_refreshHz NOTIFY changed)
    Q_PROPERTY(QVariantList refreshRates MEMBER m_refreshRates NOTIFY changed)
    Q_PROPERTY(bool autoRefresh MEMBER m_autoRefresh NOTIFY changed)
    Q_PROPERTY(QString vrrPolicy MEMBER m_vrrPolicy NOTIFY changed)
    Q_PROPERTY(bool overdriveAc MEMBER m_overdriveAc NOTIFY changed)
    Q_PROPERTY(bool overdriveBattery MEMBER m_overdriveBattery NOTIFY changed)
    Q_PROPERTY(int kbdLevel MEMBER m_kbdLevel NOTIFY changed)
    Q_PROPERTY(int kbdMax MEMBER m_kbdMax NOTIFY changed)
    // settings.aura from tailwind-g14d ({mode, colour: [r,g,b], colour2, speed, direction}) or empty
    Q_PROPERTY(QVariantMap aura MEMBER m_aura NOTIFY changed)
    // sleep, then hibernate (tailwind-g14d)
    Q_PROPERTY(int hibernateAfter MEMBER m_hibernateAfter NOTIFY changed)
    Q_PROPERTY(bool hibernateOnAc MEMBER m_hibernateOnAc NOTIFY changed)
    Q_PROPERTY(bool hibernateConfigured MEMBER m_hibernateConfigured NOTIFY changed)
    Q_PROPERTY(QStringList hibernateBlockers MEMBER m_hibernateBlockers NOTIFY changed)
    // Game mode (full Secure Boot, hibernation locked) / Hibernation mode
    Q_PROPERTY(bool hibernateLocked MEMBER m_hibernateLocked NOTIFY changed)
    Q_PROPERTY(int shutdownAfter MEMBER m_shutdownAfter NOTIFY changed)
    // "" (no UEFI), "off" (Secure Boot off in the BIOS), "game", "hibernation"
    Q_PROPERTY(QString bootMode MEMBER m_bootMode NOTIFY changed)
    // the mode waiting for confirmation at the next restart, or ""
    Q_PROPERTY(QString bootModePending MEMBER m_bootModePending NOTIFY changed)
    Q_PROPERTY(bool bootModeBusy MEMBER m_bootModeBusy NOTIFY changed)
    // touchpad gestures (tray + KWin plugin)
    Q_PROPERTY(int gestureStep MEMBER m_gestureStep NOTIFY changed)
    Q_PROPERTY(int gestureSpeed MEMBER m_gestureSpeed NOTIFY changed)
    Q_PROPERTY(bool gestureSwipe MEMBER m_gestureSwipe NOTIFY changed)
    Q_PROPERTY(bool gestureTap MEMBER m_gestureTap NOTIFY changed)
    // speaker sound profiles (tray + PipeWire filter)
    Q_PROPERTY(bool soundAvailable MEMBER m_soundAvailable NOTIFY changed)
    Q_PROPERTY(QString soundProfile MEMBER m_soundProfile NOTIFY changed)
    Q_PROPERTY(QVariantList soundCustom MEMBER m_soundCustom NOTIFY changed)
    Q_PROPERTY(QVariantList soundBands MEMBER m_soundBands NOTIFY changed)
    Q_PROPERTY(bool soundHeadphones MEMBER m_soundHeadphones NOTIFY changed)
    Q_PROPERTY(bool onHeadphones MEMBER m_onHeadphones NOTIFY changed)
    // ui state
    Q_PROPERTY(bool active READ active WRITE setActive NOTIFY activeChanged)

public:
    explicit Backend(QObject *parent = nullptr);

    bool active() const { return m_timer.isActive(); }
    QString gpuPendingText() const;
    void setActive(bool on);

    Q_INVOKABLE void refresh();
    Q_INVOKABLE void setProfile(const QString &profile);
    Q_INVOKABLE void setGpuMode(const QString &mode);
    Q_INVOKABLE void setCustomProfile(const QVariantMap &profile, bool activate);
    Q_INVOKABLE void setEcoOnBattery(bool on);
    Q_INVOKABLE void setOverdrive(bool onAc, bool onBattery);
    Q_INVOKABLE void setChargeLimit(int percent);
    Q_INVOKABLE void setKbd(int level);
    Q_INVOKABLE void setAura(const QVariantMap &effect);
    Q_INVOKABLE void setHibernate(int afterMinutes, bool onAc);
    Q_INVOKABLE void setShutdownAfter(int afterMinutes);
    Q_INVOKABLE void setBootMode(const QString &mode);
    Q_INVOKABLE void setGestures(int step, bool swipe, bool tap);
    Q_INVOKABLE void setGestureSpeed(int speed);
    Q_INVOKABLE void setFaceOptions(bool enabled, double certainty, bool saveFailed);
    Q_INVOKABLE void setFacePlace(const QString &place, bool enabled);
    Q_INVOKABLE void addFace(const QString &label);
    Q_INVOKABLE void removeFace(int id);
    Q_INVOKABLE void setSound(const QString &profile, const QVariantList &custom, bool headphones);
    Q_INVOKABLE void setRefreshRate(int hz);
    Q_INVOKABLE void setAutoRefresh(bool on);
    Q_INVOKABLE void setVrr(const QString &policy);
    Q_INVOKABLE void restart();

Q_SIGNALS:
    void changed();
    void activeChanged();
    void error(const QString &message);

private Q_SLOTS:
    void onDaemonChanged();

private:
    using Done = std::function<void(const QDBusMessage &)>;
    using Fail = std::function<void(const QString &)>;
    void call(const QDBusMessage &msg, bool system, Done onOk = {}, Fail onErr = {}, int timeoutMs = 15000);
    void refreshFace();
    void poll();
    void parseStatus(const QString &json);

    QTimer m_timer;
    int m_inFlight = 0;

    bool m_daemonAvailable = false, m_refreshAvailable = false;
    bool m_onAc = false;
    int m_batteryPercent = 0;
    QString m_batteryStatus;
    double m_watts = 0, m_hoursLeft = -1, m_energyWh = 0, m_energyFullWh = 0, m_energyDesignWh = 0;
    int m_chargeLimit = 100;
    QVariantList m_wattsHistory;
    double m_packageW = -1, m_chargerAmps = -1, m_chargerW = -1, m_batteryV = 0;
    QString m_chargerKind;
    int m_batteryCycles = 0;
    QString m_profile, m_epp, m_limits;
    bool m_boost = false;
    double m_cpuTemp = 0, m_igpuTemp = 0;
    QVariantList m_fans;
    bool m_customActive = false, m_lowPowerLimits = false;
    QVariantMap m_custom, m_limitRanges;
    QVariantList m_fanCurves;
    QString m_platformProfile, m_ppdProfile;
    QString m_gpuMode, m_gpuState, m_gpuPending, m_gpuRtd3, m_gpuMux;
    bool m_gpuLocked = false, m_gpuLockEffective = true, m_ecoOnBattery = false;
    QStringList m_gpuApps;
    int m_refreshHz = 0;
    QVariantList m_refreshRates;
    QString m_vrrPolicy;
    bool m_autoRefresh = false, m_overdriveAc = true, m_overdriveBattery = false;
    int m_kbdLevel = 0, m_kbdMax = 0;
    QVariantMap m_aura;
    int m_hibernateAfter = 0;
    bool m_hibernateOnAc = false, m_hibernateConfigured = false;
    QStringList m_hibernateBlockers, m_notices;
    bool m_hibernateLocked = false, m_bootModeBusy = false;
    int m_shutdownAfter = 0;
    QString m_bootMode, m_bootModePending;
    QVariantMap m_face;
    bool m_faceBusy = false;
    int m_gestureStep = 5;
    int m_gestureSpeed = 2;
    bool m_gestureSwipe = true, m_gestureTap = true;
    bool m_soundAvailable = false, m_soundHeadphones = false, m_onHeadphones = false;
    QString m_soundProfile;
    QVariantList m_soundCustom, m_soundBands;
};
