//! tailwind-g14d: the tailwind-g14 system daemon.
//!
//! Owns the power policy and the dGPU modes, and serves them on the system bus as
//! `io.github.dash1101.TailwindG14.Daemon`. Event-driven: it wakes for power-source changes, resume and
//! logins, plus a slow safety-net check every few minutes.

mod face;
mod gpulock;
mod hibernate;
mod policy;
mod polkit;
mod ppd;
mod secureboot;
mod smu;
mod service;
#[cfg(test)]
mod tests;

use futures_util::StreamExt;
use tailwind_hw::Sysfs;
use tailwind_ipc::{BUS_NAME, PATH};
use service::{Control, Daemon};
use std::{path::PathBuf, process::ExitCode, sync::Arc, time::Duration};
use tokio::signal::unix::{signal, SignalKind};
use zbus::Connection;

const SETTINGS: &str = "/var/lib/tailwind-g14/settings.json";
const SAFETY_NET: Duration = Duration::from_secs(300);

#[zbus::proxy(interface = "org.freedesktop.UPower", default_service = "org.freedesktop.UPower", default_path = "/org/freedesktop/UPower")]
trait UPower {
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
pub trait Login {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<zbus::zvariant::OwnedFd>;
    fn suspend(&self, interactive: bool) -> zbus::Result<()>;
    fn hibernate(&self, interactive: bool) -> zbus::Result<()>;
    fn power_off(&self, interactive: bool) -> zbus::Result<()>;
    /// (what, who, why, mode, uid, pid)
    fn list_inhibitors(&self) -> zbus::Result<Vec<(String, String, String, String, u32, u32)>>;
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    fn session_new(&self, id: String, path: zbus::zvariant::OwnedObjectPath) -> zbus::Result<()>;
}

async fn notify(conn: &Connection) {
    if let Ok(i) = conn.object_server().interface::<_, Control>(PATH).await {
        Control::changed(i.signal_emitter()).await.ok();
    }
}

async fn watch_power(conn: Connection, d: Arc<Daemon>) -> zbus::Result<()> {
    let upower = UPowerProxy::new(&conn).await?;
    let mut changes = upower.receive_on_battery_changed().await;
    changes.next().await; // the first item is the current value
    while changes.next().await.is_some() {
        // Plasma switches its per-power-source profile right away; that keeps Custom.
        d.expect_auto_switch(15);
        // USB-C chargers can flap while negotiating; settle first.
        tokio::time::sleep(Duration::from_secs(3)).await;
        d.reconcile("power source changed").await;
        notify(&conn).await;
    }
    Ok(())
}

async fn watch_logind(conn: Connection, d: Arc<Daemon>) -> zbus::Result<()> {
    let login = LoginProxy::new(&conn).await?;
    let mut sleep = login.receive_prepare_for_sleep().await?;
    let mut sessions = login.receive_session_new().await?;
    // A delay lock, so the wake alarm is set before the system actually suspends.
    let take_lock = || login.inhibit("sleep", "tailwind-g14d", "Setting the hibernate wake alarm", "delay");
    let mut lock = take_lock().await.map_err(|e| eprintln!("tailwind-g14d: sleep inhibitor: {e}")).ok();
    let mut battery = tokio::time::interval(Duration::from_secs(60));
    loop {
        tokio::select! {
            _ = battery.tick() => d.check_battery(&conn, &login).await,
            Some(s) = sleep.next() => {
                let start = s.args().map(|a| a.start).unwrap_or(false);
                if start {
                    d.expect_auto_switch(15);
                    d.before_sleep().await;
                    drop(lock.take()); // let the suspend go ahead
                } else {
                    lock = take_lock().await.map_err(|e| eprintln!("tailwind-g14d: sleep inhibitor: {e}")).ok();
                    d.expect_auto_switch(20);
                    d.after_sleep(&login).await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    d.reconcile("resume").await;
                    notify(&conn).await;
                }
            }
            Some(_) = sessions.next() => {
                // Plasma's power management starts a few seconds into the session and
                // applies its per-power-source profile; that keeps Custom.
                d.expect_auto_switch(60);
                // logind grants device ACLs to the new session; re-apply the GPU lock after it.
                tokio::time::sleep(Duration::from_secs(3)).await;
                d.reconcile("new session").await;
            }
            else => return Ok(()),
        }
    }
}

async fn watch_profile(conn: Connection, d: Arc<Daemon>) -> zbus::Result<()> {
    let p = ppd::PowerProfilesProxy::new(&conn).await?;
    let mut changes = p.receive_active_profile_changed().await;
    changes.next().await; // current value
    while let Some(c) = changes.next().await {
        let Ok(name) = c.get().await else { continue };
        if d.profile_changed(&conn, &name).await {
            notify(&conn).await;
        }
        // the firmware drops custom fan curves on every switch; Custom re-applies here
        tokio::time::sleep(Duration::from_millis(500)).await;
        d.reconcile("profile changed").await;
        notify(&conn).await;
    }
    Ok(())
}

struct Args {
    root: PathBuf,
    settings: PathBuf,
    dry_run: bool,
    session_bus: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { root: "/".into(), settings: SETTINGS.into(), dry_run: false, session_bus: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dry-run" => a.dry_run = true,
            "--session-bus" => a.session_bus = true,
            "--root" => a.root = it.next().ok_or("--root needs a directory")?.into(),
            "--settings" => a.settings = it.next().ok_or("--settings needs a file")?.into(),
            "-h" | "--help" => {
                return Err("usage: tailwind-g14d [--dry-run] [--root DIR] [--settings FILE] [--session-bus]\n  \
                     --dry-run      log intended changes without making them\n  \
                     --root DIR     use a fake sysfs tree (testing)\n  \
                     --session-bus  serve on the session bus (testing; no polkit for root)"
                    .into())
            }
            other => return Err(format!("unknown argument {other:?} (try --help)")),
        }
    }
    Ok(a)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // One-shot mode used by `tailwind-g14 setup face`: same code as the D-Bus API.
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("face") {
        let fs = Sysfs::system();
        let r = match (argv.get(1).and_then(|p| face::Place::parse(p)), argv.get(2).map(String::as_str)) {
            (Some(p), Some("on")) => face::set_place(&fs, p, true),
            (Some(p), Some("off")) => face::set_place(&fs, p, false),
            _ => Err("usage: tailwind-g14d face <lock|sudo|polkit> <on|off>".into()),
        };
        return match r {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("tailwind-g14d: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let fs = Sysfs::with_root(&args.root).dry_run(args.dry_run);
    let d = Arc::new(Daemon::new(fs, args.settings));
    d.reconcile("startup").await;
    d.restore_aura().await;

    let builder = if args.session_bus { zbus::connection::Builder::session() } else { zbus::connection::Builder::system() };
    let conn = match async { builder?.name(BUS_NAME)?.serve_at(PATH, Control(d.clone()))?.build().await }.await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("tailwind-g14d: cannot serve {BUS_NAME}: {e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("tailwind-g14d {} ready{}", env!("CARGO_PKG_VERSION"), if args.dry_run { " (dry run)" } else { "" });

    {
        let (c, dd) = (conn.clone(), d.clone());
        tokio::spawn(async move {
            if let Err(e) = watch_power(c, dd).await {
                eprintln!("tailwind-g14d: power watcher stopped: {e}");
            }
        });
        let (c, dd) = (conn.clone(), d.clone());
        tokio::spawn(async move {
            if let Err(e) = watch_profile(c, dd).await {
                eprintln!("tailwind-g14d: profile watcher stopped: {e}");
            }
        });
        let (c, dd) = (conn.clone(), d.clone());
        tokio::spawn(async move {
            if let Err(e) = watch_logind(c, dd).await {
                eprintln!("tailwind-g14d: logind watcher stopped: {e}");
            }
        });
    }

    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    let mut int = signal(SignalKind::interrupt()).expect("SIGINT handler");
    let mut tick = tokio::time::interval(SAFETY_NET);
    tick.tick().await;
    let mut smu_tick = tokio::time::interval(Duration::from_secs(10));
    smu_tick.tick().await;
    loop {
        tokio::select! {
            _ = tick.tick() => d.reconcile("periodic check").await,
            _ = smu_tick.tick() => d.reapply_low_limits().await,
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    eprintln!("tailwind-g14d: stopping");
    ExitCode::SUCCESS
}
