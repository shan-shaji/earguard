//! Reads the default sink through `pactl` (PulseAudio, or PipeWire with pipewire-pulse).

use crate::{Output, name_looks_like_headphones};
use std::process::Command;

fn pactl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C") // the output is translated otherwise
        .output()
        .map_err(|e| format!("cannot run pactl (install pulseaudio-utils): {e}"))?;
    if !out.status.success() {
        return Err(format!("pactl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg_attr(test, allow(dead_code))]
pub fn read() -> Result<Option<Output>, String> {
    Ok(parse(&pactl(&["info"])?, &pactl(&["list", "sinks"])?))
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.trim().strip_prefix(key)).map(str::trim)
}

fn parse(info: &str, sinks: &str) -> Option<Output> {
    let default = field(info, "Default Sink:")?;
    let sink = sinks.split("Sink #").find(|s| field(s, "Name:") == Some(default))?;
    let name = field(sink, "Description:").unwrap_or(default).to_string();
    let property = |key: &str| {
        field(sink, &format!("{key} = ")).map(|v| v.trim_matches('"').to_lowercase())
    };

    // "front-left: 42000 / 64% / -11.60 dB,   front-right: ..." -> the louder channel
    let words: Vec<&str> = field(sink, "Volume:").unwrap_or("").split_whitespace().collect();
    let gain_db = words
        .windows(2)
        .filter(|w| w[1].trim_end_matches(',') == "dB")
        .filter_map(|w| w[0].parse::<f64>().ok())
        .reduce(f64::max);

    let headphones = match property("device.form_factor").as_deref() {
        Some("headphone" | "headset" | "hands-free") => true,
        Some("speaker" | "portable" | "car" | "hifi" | "tv") => false,
        _ => {
            let port = field(sink, "Active Port:").unwrap_or("").to_lowercase();
            port.contains("headphone")
                || port.contains("headset")
                || name_looks_like_headphones(&name)
                || (default.starts_with("bluez") && !name.to_lowercase().contains("speaker"))
        }
    };

    Some(Output {
        name,
        headphones,
        playing: field(sink, "State:") == Some("RUNNING"),
        muted: field(sink, "Mute:") == Some("yes"),
        gain_db,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINKS: &str = r#"Sink #1
	State: RUNNING
	Name: alsa_output.pci.analog-stereo
	Description: Built-in Audio Analog Stereo
	Mute: no
	Volume: front-left: 42000 /  64% / -11.60 dB,   front-right: 45000 /  69% / -9.80 dB
	        balance 0.00
	Base Volume: 65536 / 100% / 0.00 dB
	Properties:
		device.form_factor = "internal"
	Ports:
		analog-output-speaker: Speaker (type: Speaker, priority: 10000, not available)
		analog-output-headphones: Headphones (type: Headphones, priority: 9900, available)
	Active Port: analog-output-headphones

Sink #2
	State: SUSPENDED
	Name: bluez_output.AA_BB.1
	Description: JBL Flip
	Mute: yes
	Volume: mono: 0 /   0% / -inf dB
	Properties:
		device.form_factor = "portable"
"#;

    #[test]
    fn parses_wired_headphones() {
        let out = parse("Default Sink: alsa_output.pci.analog-stereo\n", SINKS).unwrap();
        assert!(out.headphones && out.playing && !out.muted);
        assert_eq!(out.name, "Built-in Audio Analog Stereo");
        assert_eq!(out.gain_db, Some(-9.8));
    }

    #[test]
    fn built_in_speakers_are_not_headphones() {
        let sinks = SINKS.replace("Active Port: analog-output-headphones", "Active Port: analog-output-speaker");
        assert!(!parse("Default Sink: alsa_output.pci.analog-stereo", &sinks).unwrap().headphones);
    }

    #[test]
    fn parses_bluetooth() {
        let info = "Default Sink: bluez_output.AA_BB.1";
        let out = parse(info, SINKS).unwrap();
        assert!(!out.headphones && !out.playing && out.muted);
        assert_eq!(out.gain_db, Some(f64::NEG_INFINITY));
        let unknown = SINKS.replace("\t\tdevice.form_factor = \"portable\"\n", "");
        assert!(parse(info, &unknown).unwrap().headphones);
        assert_eq!(parse("Default Sink: missing", SINKS), None);
    }
}
