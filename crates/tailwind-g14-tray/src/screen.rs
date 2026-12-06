//! Internal panel refresh rate. Backends, tried in order:
//!   - kscreen-doctor (KDE Plasma, X11 or Wayland; also adaptive sync),
//!   - wlr-randr (wlroots compositors: Sway, Hyprland, labwc, ...),
//!   - xrandr (any X11 session).
//!
//! GNOME on Wayland has no CLI for this; the controls then stay hidden.

use serde::Deserialize;
use tokio::process::Command;

#[derive(Deserialize)]
struct Doc {
    outputs: Vec<Output>,
}

#[derive(Deserialize)]
struct Output {
    name: String,
    enabled: bool,
    #[serde(rename = "currentModeId")]
    current: Option<String>,
    modes: Vec<Mode>,
    /// KScreen::Output::VrrPolicy: 0 never, 1 always, 2 automatic. Only reported by
    /// the Wayland backend (KDE 6.3 has no capabilities field in this JSON).
    #[serde(rename = "vrrPolicy")]
    vrr_policy: Option<u32>,
}

/// Adaptive sync (variable refresh) policy, as KDE names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vrr {
    Never,
    Always,
    Automatic,
}

impl Vrr {
    pub const ALL: [Vrr; 3] = [Vrr::Never, Vrr::Automatic, Vrr::Always];

    pub fn as_str(self) -> &'static str {
        match self {
            Vrr::Never => "never",
            Vrr::Always => "always",
            Vrr::Automatic => "automatic",
        }
    }

    pub fn parse(s: &str) -> Option<Vrr> {
        Vrr::ALL.into_iter().find(|v| v.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Vrr::Never => "Off",
            Vrr::Automatic => "Games only",
            Vrr::Always => "Always (dynamic)",
        }
    }

    fn from_kscreen(v: u32) -> Option<Vrr> {
        match v {
            0 => Some(Vrr::Never),
            1 => Some(Vrr::Always),
            2 => Some(Vrr::Automatic),
            _ => None,
        }
    }
}

#[derive(Deserialize, Clone)]
struct Mode {
    id: String,
    #[serde(rename = "refreshRate")]
    hz: f64,
    size: Size,
}

#[derive(Deserialize, Clone, PartialEq)]
struct Size {
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    KScreen,
    Wlr,
    Xrandr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub backend: Backend,
    pub output: String,
    pub current_hz: u32,
    /// Distinct rates at the current resolution, ascending.
    pub rates: Vec<u32>,
    /// None when the session cannot do variable refresh (X11).
    pub vrr: Option<Vrr>,
    /// Per rate, what the backend needs to select it (kscreen mode id, wlr-randr
    /// "WxH@RHz", xrandr "WxH RATE").
    mode_ids: Vec<(u32, String)>,
}

impl Panel {
    pub fn max_hz(&self) -> u32 {
        self.rates.last().copied().unwrap_or(self.current_hz)
    }

    /// The available rate closest to `hz`.
    pub fn closest(&self, hz: u32) -> u32 {
        self.rates.iter().copied().min_by_key(|r| r.abs_diff(hz)).unwrap_or(self.current_hz)
    }
}

async fn stdout(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub async fn read() -> Option<Panel> {
    if let Some(p) = stdout("kscreen-doctor", &["-j"]).await.and_then(|j| parse(&j)) {
        return Some(p);
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(p) = stdout("wlr-randr", &["--json"]).await.and_then(|j| parse_wlr(&j)) {
            return Some(p);
        }
    }
    if std::env::var_os("DISPLAY").is_some() && std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland") {
        return stdout("xrandr", &["--query"]).await.and_then(|t| parse_xrandr(&t));
    }
    None
}

#[derive(Deserialize)]
struct WlrOutput {
    name: String,
    enabled: bool,
    modes: Vec<WlrMode>,
}

#[derive(Deserialize)]
struct WlrMode {
    width: u32,
    height: u32,
    refresh: f64,
    #[serde(default)]
    current: bool,
}

fn from_modes(backend: Backend, output: String, size: (u32, u32), cur_hz: f64, modes: &[(u32, u32, f64, String)]) -> Panel {
    let mut mode_ids: Vec<(u32, String)> =
        modes.iter().filter(|m| (m.0, m.1) == size).map(|m| (m.2.round() as u32, m.3.clone())).collect();
    mode_ids.sort_by_key(|(hz, _)| *hz);
    mode_ids.dedup_by_key(|(hz, _)| *hz);
    Panel {
        backend,
        output,
        current_hz: cur_hz.round() as u32,
        rates: mode_ids.iter().map(|(h, _)| *h).collect(),
        vrr: None,
        mode_ids,
    }
}

fn parse_wlr(json: &str) -> Option<Panel> {
    let outs: Vec<WlrOutput> = serde_json::from_str(json).ok()?;
    let o = outs.into_iter().find(|o| o.enabled && o.name.starts_with("eDP"))?;
    let cur = o.modes.iter().find(|m| m.current)?;
    let modes: Vec<_> =
        o.modes.iter().map(|m| (m.width, m.height, m.refresh, format!("{}x{}@{:.6}Hz", m.width, m.height, m.refresh))).collect();
    Some(from_modes(Backend::Wlr, o.name, (cur.width, cur.height), cur.refresh, &modes))
}

/// `xrandr --query`: "eDP connected primary 2560x1600+0+0 ..." then mode lines like
/// "   2560x1600    165.00*+  60.00 +".
fn parse_xrandr(text: &str) -> Option<Panel> {
    let mut lines = text.lines();
    let output = loop {
        let l = lines.next()?;
        if l.starts_with("eDP") && l.contains(" connected") {
            break l.split_whitespace().next()?.to_string();
        }
    };
    let (mut modes, mut current) = (Vec::new(), None);
    for l in lines.take_while(|l| l.starts_with(char::is_whitespace)) {
        let mut w = l.split_whitespace();
        let Some((wd, ht)) = w.next().and_then(|r| r.split_once('x')) else { continue };
        let (Ok(wd), Ok(ht)) = (wd.parse::<u32>(), ht.trim_end_matches('i').parse::<u32>()) else { continue };
        for r in w {
            let is_cur = r.contains('*');
            let Ok(hz) = r.trim_end_matches(['*', '+']).parse::<f64>() else { continue };
            if is_cur {
                current = Some((wd, ht, hz));
            }
            modes.push((wd, ht, hz, format!("{wd}x{ht} {hz:.2}")));
        }
    }
    let (wd, ht, hz) = current?;
    Some(from_modes(Backend::Xrandr, output, (wd, ht), hz, &modes))
}

fn parse(json: &str) -> Option<Panel> {
    let doc: Doc = serde_json::from_str(json).ok()?;
    let o = doc.outputs.into_iter().find(|o| o.enabled && o.name.starts_with("eDP"))?;
    let cur = o.modes.iter().find(|m| Some(&m.id) == o.current.as_ref())?.clone();
    let mut mode_ids: Vec<(u32, String)> =
        o.modes.iter().filter(|m| m.size == cur.size).map(|m| (m.hz.round() as u32, m.id.clone())).collect();
    mode_ids.sort_by_key(|(hz, _)| *hz);
    mode_ids.dedup_by_key(|(hz, _)| *hz);
    let vrr = o.vrr_policy.and_then(Vrr::from_kscreen);
    Some(Panel {
        backend: Backend::KScreen,
        output: o.name,
        current_hz: cur.hz.round() as u32,
        rates: mode_ids.iter().map(|(h, _)| *h).collect(),
        vrr,
        mode_ids,
    })
}

async fn doctor(arg: String) -> Result<(), String> {
    let st = Command::new("kscreen-doctor").arg(&arg).output().await.map_err(|e| format!("kscreen-doctor: {e}"))?;
    if st.status.success() {
        Ok(())
    } else {
        Err(format!("kscreen-doctor {arg} failed: {}", String::from_utf8_lossy(&st.stderr).trim()))
    }
}

/// Switch to the rate closest to `hz`, reading the panel's state fresh first (KDE may
/// have changed it since we last looked).
pub async fn set_rate(hz: u32) -> Result<(), String> {
    let p = read().await.ok_or("internal panel not found")?;
    set(&p, hz).await
}

pub async fn set_vrr(policy: Vrr) -> Result<(), String> {
    let p = read().await.ok_or("internal panel not found")?;
    if p.vrr.is_none() || p.backend != Backend::KScreen {
        return Err("adaptive sync control needs the Plasma (Wayland) session".into());
    }
    doctor(format!("output.{}.vrrpolicy.{}", p.output, policy.as_str())).await
}

pub async fn set(panel: &Panel, hz: u32) -> Result<(), String> {
    let hz = panel.closest(hz);
    if hz == panel.current_hz {
        return Ok(());
    }
    let (_, id) = panel.mode_ids.iter().find(|(h, _)| *h == hz).ok_or("no such mode")?;
    match panel.backend {
        Backend::KScreen => doctor(format!("output.{}.mode.{id}", panel.output)).await,
        Backend::Wlr => run("wlr-randr", &["--output", &panel.output, "--mode", id]).await,
        Backend::Xrandr => {
            let (size, rate) = id.split_once(' ').ok_or("bad mode")?;
            run("xrandr", &["--output", &panel.output, "--mode", size, "--rate", rate]).await
        }
    }
}

async fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let st = Command::new(cmd).args(args).output().await.map_err(|e| format!("{cmd}: {e}"))?;
    if st.status.success() {
        Ok(())
    } else {
        Err(format!("{cmd} failed: {}", String::from_utf8_lossy(&st.stderr).trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"outputs":[{"name":"eDP","enabled":true,"currentModeId":"92","modes":[
        {"id":"92","refreshRate":165.009,"size":{"width":2560,"height":1600}},
        {"id":"93","refreshRate":60.002,"size":{"width":2560,"height":1600}},
        {"id":"94","refreshRate":60.0,"size":{"width":1920,"height":1200}}]},
        {"name":"HDMI-1","enabled":false,"modes":[]}]}"#;

    #[test]
    fn parses_xrandr_and_wlr_randr() {
        let x = "Screen 0: minimum 320 x 200\neDP connected primary 2560x1600+0+0 (normal) 301mm x 188mm\n   2560x1600    165.00*+  60.00 +\n   1920x1200    165.00    60.00  \nHDMI-A-0 disconnected\n";
        let p = parse_xrandr(x).unwrap();
        assert_eq!((p.backend, p.output.as_str(), p.current_hz), (Backend::Xrandr, "eDP", 165));
        assert_eq!(p.rates, [60, 165]);
        assert!(p.mode_ids.iter().any(|(h, m)| *h == 60 && m == "2560x1600 60.00"));
        let w = r#"[{"name":"eDP-1","enabled":true,"modes":[{"width":2560,"height":1600,"refresh":165.009,"preferred":true,"current":true},{"width":2560,"height":1600,"refresh":60.0,"preferred":false,"current":false}]}]"#;
        let p = parse_wlr(w).unwrap();
        assert_eq!((p.backend, p.current_hz, p.rates.clone()), (Backend::Wlr, 165, vec![60, 165]));
        assert!(p.mode_ids.iter().any(|(h, m)| *h == 60 && m == "2560x1600@60.000000Hz"));
    }

    #[test]
    fn parses_panel_rates_at_current_size() {
        let p = parse(SAMPLE).unwrap();
        assert_eq!((p.output.as_str(), p.current_hz), ("eDP", 165));
        assert_eq!(p.rates, [60, 165]);
        assert_eq!(p.closest(50), 60);
        assert_eq!(p.max_hz(), 165);
        assert_eq!(p.vrr, None, "X11 reports no VRR capability");
    }

    #[test]
    fn wayland_vrr_policy() {
        let j = r#"{"outputs":[{"name":"eDP-1","enabled":true,"currentModeId":"1","vrrPolicy":2,"modes":[
            {"id":"1","refreshRate":120.0,"size":{"width":2560,"height":1600}},
            {"id":"2","refreshRate":90.0,"size":{"width":2560,"height":1600}}]}]}"#;
        let p = parse(j).unwrap();
        assert_eq!(p.vrr, Some(Vrr::Automatic));
        assert_eq!(p.rates, [90, 120]);
        assert_eq!(Vrr::parse("always"), Some(Vrr::Always));
    }
}
