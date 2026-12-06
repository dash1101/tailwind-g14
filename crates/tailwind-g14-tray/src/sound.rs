//! Speaker sound profiles: parameters for the "G14 speaker tuning" PipeWire filter chain
//! (packaging/pipewire/tailwind-g14-speakers.conf), set live with `pw-cli set-param`.
//! The filter sits in front of the laptop's analog output (speakers and the headphone
//! jack share it); headphones get a flat response unless the user wants the EQ there too.

use serde::{Deserialize, Serialize};
use tokio::process::Command;

pub const NODE: &str = "tailwind_g14_speakers";
/// The filter config template (packaging/pipewire); @SINK@ = the speaker output's node name.
const TEMPLATE: &str = include_str!("../../../packaging/pipewire/tailwind-g14-speakers.conf");
pub const BANDS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

/// One complete setting of the filter (gains in dB, frequencies in Hz).
#[derive(Debug, Clone, PartialEq)]
pub struct Tuning {
    pub highpass_hz: f64,
    pub bass_db: f64,
    pub bands_db: [f64; 10],
    pub treble_db: f64,
}

impl Tuning {
    pub const FLAT: Tuning = Tuning { highpass_hz: 20.0, bass_db: 0.0, bands_db: [0.0; 10], treble_db: 0.0 };

    /// Preamp so boosts can't clip: the largest boost (shelves and peaks overlap a
    /// little, hence the extra 1 dB when anything is boosted).
    pub fn preamp_db(&self) -> f64 {
        let max = self.bands_db.iter().copied().chain([self.bass_db, self.treble_db]).fold(0.0f64, f64::max);
        if max > 0.0 {
            -(max + 1.0)
        } else {
            0.0
        }
    }

    /// `pw-cli` Props params: name, value pairs.
    pub fn params(&self) -> Vec<(String, f64)> {
        let mut p = vec![
            ("pre:Mult".to_string(), 10f64.powf(self.preamp_db() / 20.0)),
            ("hp:Freq".to_string(), self.highpass_hz),
            ("ls:Gain".to_string(), self.bass_db),
            ("hs:Gain".to_string(), self.treble_db),
        ];
        for (f, g) in BANDS.iter().zip(self.bands_db) {
            p.push((format!("b{f}:Gain"), g));
        }
        p
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Flat,
    /// Tuned for the G14's small speakers: protect them from deep bass, fill in the
    /// upper bass, clear the boxy mids, lift presence and air.
    Speakers,
    Bass,
    Voice,
    Custom,
}

impl Profile {
    pub const ALL: [Profile; 5] = [Profile::Speakers, Profile::Bass, Profile::Voice, Profile::Flat, Profile::Custom];

    pub fn as_str(self) -> &'static str {
        match self {
            Profile::Flat => "flat",
            Profile::Speakers => "speakers",
            Profile::Bass => "bass",
            Profile::Voice => "voice",
            Profile::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.as_str() == s)
    }

    pub fn tuning(self, custom: &[f64; 10]) -> Tuning {
        match self {
            Profile::Flat => Tuning::FLAT,
            Profile::Speakers => Tuning {
                highpass_hz: 100.0,
                bass_db: 4.0,
                bands_db: [0.0, 0.0, 1.0, 0.5, -2.0, -0.5, 1.0, 2.5, 2.0, 1.0],
                treble_db: 1.5,
            },
            Profile::Bass => Tuning {
                highpass_hz: 80.0,
                bass_db: 6.0,
                bands_db: [0.0, 1.0, 3.0, 1.5, -1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
                treble_db: 0.0,
            },
            Profile::Voice => Tuning {
                highpass_hz: 160.0,
                bass_db: -1.0,
                bands_db: [0.0, 0.0, -1.0, -1.5, -1.0, 1.0, 3.0, 3.5, 1.5, 0.0],
                treble_db: 0.0,
            },
            Profile::Custom => Tuning { highpass_hz: 90.0, bass_db: 0.0, bands_db: *custom, treble_db: 0.0 },
        }
    }
}

async fn output(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(cmd).args(args).output().await.map_err(|e| format!("{cmd}: {e}"))?;
    if !o.status.success() {
        return Err(format!("{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// PipeWire object id of the filter, if it is running.
pub async fn node_id() -> Option<u32> {
    let dump = output("pw-dump", &[]).await.ok()?;
    let v: serde_json::Value = serde_json::from_str(&dump).ok()?;
    v.as_array()?.iter().find_map(|o| {
        (o.pointer("/info/props/node.name")?.as_str()? == NODE).then(|| o.get("id")?.as_u64())?.map(|i| i as u32)
    })
}

pub async fn apply(t: &Tuning) -> Result<(), String> {
    let id = node_id().await.ok_or("the speaker tuning filter isn't running (filter-chain.service)")?;
    let list: Vec<String> = t.params().into_iter().map(|(k, v)| format!("\"{k}\" {v:.4}")).collect();
    output("pw-cli", &["set-param", &id.to_string(), "Props", &format!("{{ params = [ {} ] }}", list.join(" "))]).await?;
    Ok(())
}

/// The built-in speaker output: the sink that has a speaker port. Returns
/// (node name, active port).
pub async fn speaker_sink() -> Option<(String, String)> {
    let text = output("pactl", &["list", "sinks"]).await.ok()?;
    parse_speaker_sink(&text)
}

pub fn parse_speaker_sink(text: &str) -> Option<(String, String)> {
    let (mut name, mut active, mut has_speaker) = (None, String::new(), false);
    for l in text.lines().map(str::trim).chain(std::iter::once("Sink #end")) {
        if l.starts_with("Sink #") {
            if has_speaker {
                return name.map(|n| (n, active));
            }
            (name, active, has_speaker) = (None, String::new(), false);
        } else if let Some(n) = l.strip_prefix("Name: ") {
            name = Some(n.to_string());
        } else if let Some(p) = l.strip_prefix("Active Port: ") {
            active = p.to_string();
        } else if l.starts_with("analog-output-speaker") {
            has_speaker = true;
        }
    }
    None
}

/// True when the speaker output is switched to the headphone jack.
pub async fn on_headphones() -> bool {
    speaker_sink().await.is_some_and(|(_, port)| port.contains("headphones"))
}

/// Write the per-user filter config for this machine's speaker output and (re)start
/// PipeWire's filter-chain service when it changed. Returns whether anything changed.
pub async fn ensure_filter() -> Result<bool, String> {
    let (sink, _) = speaker_sink().await.ok_or("no speaker output found (PipeWire/pactl)")?;
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .ok_or("no config directory")?
        .join("pipewire/filter-chain.conf.d");
    let path = dir.join("tailwind-g14-speakers.conf");
    let want = TEMPLATE.replace("@SINK@", &sink);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(want.as_str()) {
        return Ok(false);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(&path, want).map_err(|e| e.to_string())?;
    output("systemctl", &["--user", "enable", "filter-chain.service"]).await?;
    output("systemctl", &["--user", "restart", "filter-chain.service"]).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preamp_covers_the_largest_boost() {
        assert_eq!(Tuning::FLAT.preamp_db(), 0.0);
        let t = Profile::Bass.tuning(&[0.0; 10]);
        assert_eq!(t.preamp_db(), -7.0);
        let p = t.params();
        let mult = p.iter().find(|(k, _)| k == "pre:Mult").unwrap().1;
        assert!((mult - 10f64.powf(-7.0 / 20.0)).abs() < 1e-9);
        assert_eq!(p.len(), 4 + 10);
        assert!(p.iter().any(|(k, v)| k == "b125:Gain" && *v == 3.0));
    }

    #[test]
    fn finds_the_speaker_sink() {
        let t = "Sink #61\n\tName: alsa_output.pci-0000_01_00.1.hdmi-stereo\n\tPorts:\n\t\thdmi-output-0: HDMI\n\tActive Port: hdmi-output-0\nSink #62\n\tName: alsa_output.pci-0000_65_00.6.analog-stereo\n\tPorts:\n\t\tanalog-output-speaker: Speakers (type: Speaker)\n\t\tanalog-output-headphones: Headphones\n\tActive Port: analog-output-headphones\n";
        assert_eq!(
            parse_speaker_sink(t),
            Some(("alsa_output.pci-0000_65_00.6.analog-stereo".into(), "analog-output-headphones".into()))
        );
        assert_eq!(parse_speaker_sink("Sink #1\n\tName: x\n"), None);
        assert!(TEMPLATE.contains("@SINK@"));
    }

    #[test]
    fn custom_uses_the_users_bands() {
        let mut c = [0.0; 10];
        c[3] = -4.0;
        let t = Profile::Custom.tuning(&c);
        assert_eq!(t.bands_db[3], -4.0);
        assert_eq!(t.preamp_db(), 0.0, "cuts need no preamp");
        assert_eq!(Profile::parse("voice"), Some(Profile::Voice));
    }
}
