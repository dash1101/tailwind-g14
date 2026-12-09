use clap::{Parser, Subcommand};
use tailwind_hw::{armoury::Attr, gpu::Mux, power, Snapshot, Sysfs};
use tailwind_ipc::{GpuMode, SecureBoot, Status};
use std::{process::ExitCode, thread, time::Duration};

/// Control and inspect the ASUS ROG Zephyrus G14.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Read hardware from this directory instead of / (for testing with fixtures)
    #[arg(long, global = true, hide = true)]
    root: Option<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show power, profile, CPU, GPU, display and thermal state (default)
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Set the laptop up (run with sudo): fixes and optional features, all undoable.
    /// `tailwind-g14 setup --help` lists the steps.
    #[command(disable_help_flag = true)]
    Setup {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Show or set the NVIDIA GPU mode: auto, eco (kept off, live), integrated (off after
    /// reboot) or ultimate (NVIDIA drives the screen, after reboot)
    Gpu {
        mode: Option<GpuMode>,
        /// Also lock the GPU automatically whenever on battery (in auto mode)
        #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
        eco_on_battery: Option<bool>,
    },
    /// Show or switch Game mode (full Secure Boot, for anti-cheat that requires it; no
    /// hibernation) and Hibernation mode (Secure Boot stays on in the BIOS, hibernation
    /// works). Switches at the next restart; `--sleep-shutdown` sets how long the laptop
    /// sleeps on battery in Game mode before shutting down cleanly.
    Mode {
        #[arg(value_parser = ["game", "hibernation"])]
        mode: Option<String>,
        /// Minutes asleep on battery before shutting down in Game mode (0 = never)
        #[arg(long, value_name = "MINUTES")]
        sleep_shutdown: Option<u32>,
    },
    /// Average the battery's power draw over a period (run on battery)
    Measure {
        /// Seconds to measure
        #[arg(long, default_value_t = 60)]
        secs: u64,
        /// Seconds between samples
        #[arg(long, default_value_t = 2)]
        every: u64,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let fs = cli.root.map(Sysfs::with_root).unwrap_or_else(Sysfs::system);
    match cli.cmd.unwrap_or(Cmd::Status { json: false }) {
        Cmd::Status { json } => {
            let s = Snapshot::read(&fs);
            if json {
                println!("{}", serde_json::to_string_pretty(&s).expect("snapshot serializes"));
            } else {
                print_status(&s);
            }
            ExitCode::SUCCESS
        }
        Cmd::Measure { secs, every } => measure(&fs, secs, every.max(1)),
        Cmd::Setup { args } => {
            use std::os::unix::process::CommandExt;
            let setup = std::env::var("TAILWIND_G14_SETUP").unwrap_or_else(|_| "/usr/libexec/tailwind-g14/setup".into());
            let err = std::process::Command::new(&setup).args(&args).exec();
            eprintln!("tailwind-g14: cannot run {setup}: {err}");
            ExitCode::FAILURE
        }
        Cmd::Mode { mode, sleep_shutdown } => match boot_mode(mode, sleep_shutdown) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("tailwind-g14: {e}");
                ExitCode::FAILURE
            }
        },
        Cmd::Gpu { mode, eco_on_battery } => match gpu(mode, eco_on_battery) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("tailwind-g14: {e}");
                ExitCode::FAILURE
            }
        },
    }
}

fn parse_on_off(s: &str) -> Result<bool, String> {
    match s {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        _ => Err("expected on or off".into()),
    }
}

#[zbus::proxy(interface = "io.github.dash1101.TailwindG14.Daemon1", default_service = "io.github.dash1101.TailwindG14.Daemon", default_path = "/io/github/dash1101/TailwindG14/Daemon")]
trait Control {
    fn get_status(&self) -> zbus::Result<String>;
    fn set_gpu_mode(&self, mode: &str) -> zbus::Result<()>;
    fn set_eco_on_battery(&self, enabled: bool) -> zbus::Result<()>;
    fn set_secure_boot_mode(&self, mode: &str) -> zbus::Result<String>;
    fn set_shutdown_after(&self, after_min: u32) -> zbus::Result<()>;
}

/// How to confirm a switch in shim's MokManager at the next restart.
pub const CONFIRM_STEPS: &str = "Restart now. A blue screen appears before Linux starts:
  1. Press any key within 10 seconds (missed it? restart again).
  2. Choose \"Change Secure Boot state\".
  3. Each time it asks for a character of the password, type 1 and press Enter.
  4. Choose \"Yes\", then \"Reboot\".";

fn boot_mode(mode: Option<String>, sleep_shutdown: Option<u32>) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let conn = zbus::Connection::system().await.map_err(|e| e.to_string())?;
        let ctl = ControlProxy::new(&conn).await.map_err(|e| e.to_string())?;
        let failed = |e: zbus::Error| match e {
            zbus::Error::MethodError(_, Some(m), _) => m,
            e => format!("{e}\n(is tailwind-g14d running? systemctl status tailwind-g14d)"),
        };
        if let Some(min) = sleep_shutdown {
            ctl.set_shutdown_after(min).await.map_err(failed)?;
        }
        let requested = match &mode {
            Some(m) => Some(ctl.set_secure_boot_mode(m).await.map_err(failed)?),
            None => None,
        };
        let s = Status::from_json(&ctl.get_status().await.map_err(failed)?).map_err(|e| e.to_string())?;
        let Some(sb) = s.secure_boot else {
            println!("mode       - (not booted with UEFI)");
            return Ok(());
        };
        if !sb.firmware {
            println!("mode       Secure Boot is off in the BIOS: hibernation works, Secure Boot games refuse to start");
        } else {
            println!("mode       {}", SecureBoot::mode_name(sb.validation));
        }
        println!("hibernate  {}", if s.hibernate_locked { "locked (the kernel refuses in Game mode)" } else { "available" });
        if s.hibernate_locked {
            let m = s.settings.shutdown_after_min;
            println!("asleep     {}", if m == 0 { "stays asleep on battery".into() } else { format!("shuts down after {} on battery", hm(m)) });
            println!("battery    shuts down at 6 %, after a 60 s warning");
        }
        if let Some(r) = requested {
            println!("\n{r}.");
        }
        if let Some(v) = sb.pending {
            println!("\nSwitching to {} at the next restart.\n{CONFIRM_STEPS}", SecureBoot::mode_name(v));
        }
        Ok(())
    })
}

fn hm(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn gpu(mode: Option<GpuMode>, eco_on_battery: Option<bool>) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let conn = zbus::Connection::system().await.map_err(|e| e.to_string())?;
        let ctl = ControlProxy::new(&conn).await.map_err(|e| e.to_string())?;
        let not_running = |e: zbus::Error| format!("{e}\n(is tailwind-g14d running? systemctl status tailwind-g14d)");
        if let Some(m) = mode {
            ctl.set_gpu_mode(m.as_str()).await.map_err(not_running)?;
        }
        if let Some(b) = eco_on_battery {
            ctl.set_eco_on_battery(b).await.map_err(not_running)?;
        }
        let s = Status::from_json(&ctl.get_status().await.map_err(not_running)?).map_err(|e| e.to_string())?;
        println!("mode       {}", s.settings.gpu_mode.label());
        println!("now        {}", s.effective_gpu_mode().label());
        println!("eco on battery  {}", if s.settings.eco_on_battery { "on" } else { "off" });
        if let Some(p) = s.gpu_pending_reboot {
            println!("pending    {} after reboot", p.label());
        }
        if let Some(g) = &s.hw.dgpu {
            if g.on_bus() {
                println!("state      {}", if g.asleep() { "asleep" } else { "active" });
            }
        }
        let users: Vec<String> = s.gpu_users.iter().map(|u| format!("{} ({})", u.name, u.pid)).collect();
        if !users.is_empty() {
            println!("open by    {}", users.join(", "));
        }
        Ok(())
    })
}

fn hours(h: f64) -> String {
    let m = (h * 60.0).round() as u64;
    format!("{}h {:02}m", m / 60, m % 60)
}

fn limit(a: &Option<Attr>) -> String {
    match a {
        Some(a) => match (a.min, a.max) {
            (Some(lo), Some(hi)) => format!("{} W ({lo}-{hi})", a.current),
            _ => format!("{} W", a.current),
        },
        None => "-".into(),
    }
}

fn row(label: &str, value: impl AsRef<str>) {
    println!("{label:<10} {}", value.as_ref());
}

fn print_status(s: &Snapshot) {
    let mut p = vec![match s.on_ac {
        Some(true) => "AC".to_string(),
        Some(false) => "battery".into(),
        None => "?".into(),
    }];
    if let Some(b) = &s.battery {
        p.push(format!("{}% {}", b.capacity_pct, b.status.to_lowercase()));
        if let Some(w) = b.power_w {
            p.push(format!("{w:.1} W"));
        }
        if let Some(h) = b.hours_left() {
            p.push(format!("{} {}", hours(h), if b.status == "Charging" { "to full" } else { "left" }));
        }
        if let Some(h) = b.health_pct() {
            p.push(format!("health {h:.0}%"));
        }
        if let Some(l) = b.charge_limit_pct {
            p.push(format!("limit {l}%"));
        }
    }
    row("Power", p.join(" · "));
    row("Profile", format!("{}   ({})", s.profile.as_deref().unwrap_or("?"), s.profile_choices.join(" / ")));
    if let Some(c) = &s.cpu {
        let mut v = Vec::new();
        if let Some(m) = &c.pstate_mode {
            v.push(format!("amd-pstate {m}"));
        }
        if let Some(e) = &c.epp {
            v.push(format!("EPP {e}"));
        }
        if let Some(b) = c.boost {
            v.push(format!("boost {}", if b { "on" } else { "off" }));
        }
        if let Some(m) = c.max_mhz {
            v.push(format!("max {:.2} GHz", m as f64 / 1000.0));
        }
        row("CPU", v.join(" · "));
    }
    if let Some(l) = &s.limits {
        row("Limits", format!("PL1 {} · PL2 {} · PL3 {}", limit(&l.pl1), limit(&l.pl2), limit(&l.pl3)));
    }
    if !s.fans.is_empty() {
        let v: Vec<String> = s
            .fans
            .iter()
            .map(|f| {
                let fan = match f.fan {
                    tailwind_hw::fans::Fan::Cpu => "CPU",
                    tailwind_hw::fans::Fan::Gpu => "GPU",
                };
                format!("{fan} {} curve", if f.custom { "custom" } else { "built-in" })
            })
            .collect();
        row("Fans", v.join(" · "));
    }
    if let Some(g) = &s.dgpu {
        let mut v = Vec::new();
        match (&g.pci, g.disabled_in_firmware) {
            (None, Some(true)) => v.push("off (disabled in firmware)".to_string()),
            (None, _) => v.push("not on PCI bus".to_string()),
            (Some(pci), _) => {
                v.push(format!("{} at {pci}", g.id.as_deref().unwrap_or("NVIDIA")));
                v.push(g.driver.clone().unwrap_or_else(|| "no driver".into()));
                v.push(match g.runtime_status.as_deref() {
                    Some("suspended") => "asleep (D3)".to_string(),
                    Some(o) => o.to_string(),
                    None => "?".into(),
                });
                if let Some(r) = &g.rtd3 {
                    v.push(format!("RTD3 {r}"));
                }
            }
        }
        if let Some(m) = g.mux {
            v.push(format!("MUX {}", if m == Mux::Hybrid { "hybrid" } else { "dGPU" }));
        }
        row("dGPU", v.join(" · "));
    }
    let mut d: Vec<String> = s.backlights.iter().map(|b| format!("{} {:.0}%", b.name, b.percent())).collect();
    if let Some(o) = s.panel_overdrive {
        d.push(format!("overdrive {}", if o { "on" } else { "off" }));
    }
    row("Display", d.join(" · "));
    if let Some(k) = &s.kbd {
        row("Keyboard", format!("backlight {}/{}", k.level, k.max));
    }
    if let Some(t) = &s.thermal {
        let mut v = Vec::new();
        if let Some(c) = t.cpu_c {
            v.push(format!("CPU {c:.0} °C"));
        }
        if let Some(c) = t.igpu_c {
            v.push(format!("iGPU {c:.0} °C"));
        }
        if !t.fans.is_empty() {
            v.push(format!("fans {}", t.fans.iter().map(|f| format!("{} rpm", f.rpm)).collect::<Vec<_>>().join(" / ")));
        }
        row("Thermal", v.join(" · "));
    }
    for w in &s.warnings {
        eprintln!("warning: {w}");
    }
}

fn measure(fs: &Sysfs, secs: u64, every: u64) -> ExitCode {
    let n = (secs / every).max(1);
    let mut samples = Vec::with_capacity(n as usize);
    for i in 0..n {
        match power::battery(fs) {
            Ok(Some(b)) if b.status == "Discharging" => {
                if let Some(w) = b.power_w {
                    samples.push(w);
                    eprint!("\r{:>3}/{n}  {w:5.2} W", i + 1);
                }
            }
            Ok(Some(b)) => {
                eprintln!("battery is {}: unplug the charger to measure", b.status.to_lowercase());
                return ExitCode::FAILURE;
            }
            Ok(None) => {
                eprintln!("no battery found");
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
        if i + 1 < n {
            thread::sleep(Duration::from_secs(every));
        }
    }
    eprintln!();
    let avg = samples.iter().sum::<f64>() / samples.len() as f64;
    let min = samples.iter().cloned().fold(f64::MAX, f64::min);
    let max = samples.iter().cloned().fold(f64::MIN, f64::max);
    println!("average {avg:.2} W  (min {min:.2}, max {max:.2}, {} samples over {secs}s)", samples.len());
    ExitCode::SUCCESS
}
