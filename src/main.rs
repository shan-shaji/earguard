//! earguard: warns when headphone volume is likely loud enough to harm hearing.

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod monitor;
mod notify;
mod service;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

use monitor::{Monitor, Reading};
use std::time::{Duration, Instant};

const HELP: &str = "\
earguard - notifies you when headphone volume is too loud

USAGE: earguard [COMMAND] [OPTIONS]

COMMANDS:
  run          Monitor in the foreground (default)
  status       Show the current device and estimated level
  test-notify  Send a sample notification
  install      Start at login, using the options given
  uninstall    Remove the login service

OPTIONS:
  --threshold <dB>   Alert at or above this estimated level [default: 85]
  --max-db <dB>      Loudness of your headphones at 100% volume [default: 100]
  --sustain <secs>   How long it must stay loud before alerting [default: 5]
  --remind <mins>    Repeat interval while it stays loud [default: 10]
  --include <text>   Always treat devices whose name contains this as headphones
  --exclude <text>   Never treat devices whose name contains this as headphones
  -h, --help         Show this help

Levels are estimated from the volume setting, not measured at your ear.";

/// State of the current default output device.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub headphones: bool,
    pub playing: bool,
    pub muted: bool,
    /// Volume relative to full (0 = maximum). None if the OS cannot control it.
    pub gain_db: Option<f64>,
}

/// Fallback for devices the OS does not identify as headphones.
pub fn name_looks_like_headphones(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "headphone",
        "headset",
        "earphone",
        "earbud",
        "earpod",
        "airpod",
        "buds",
    ]
    .iter()
    .any(|w| n.contains(w))
}

#[derive(Debug, Clone, PartialEq)]
struct Config {
    threshold: f64,
    max_db: f64,
    sustain: Duration,
    remind: Duration,
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Config {
    fn is_headphones(&self, out: &Output) -> bool {
        let name = out.name.to_lowercase();
        let matches = |list: &[String]| list.iter().any(|s| name.contains(&s.to_lowercase()));
        !matches(&self.exclude) && (out.headphones || matches(&self.include))
    }

    fn level(&self, out: &Output) -> Option<f64> {
        out.gain_db.map(|g| self.max_db + g)
    }

    fn reading(&self, out: Option<&Output>) -> Reading {
        match out {
            Some(o) if self.is_headphones(o) => match self.level(o) {
                Some(db) if db >= self.threshold && o.playing && !o.muted => Reading::Loud(db),
                Some(db) if db >= self.threshold => Reading::Paused,
                _ => Reading::Safe,
            },
            _ => Reading::Safe,
        }
    }
}

/// Returns the command and its config, or an error message.
fn parse_args(args: &[String]) -> Result<(String, Config), String> {
    let mut cfg = Config {
        threshold: 85.0,
        max_db: 100.0,
        sustain: Duration::from_secs(5),
        remind: Duration::from_secs(300),
        include: vec![],
        exclude: vec![],
    };
    let mut command = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(("help".into(), cfg));
        }
        if !arg.starts_with('-') {
            if command.replace(arg.clone()).is_some() {
                return Err(format!("unexpected argument '{arg}'"));
            }
            continue;
        }
        if ![
            "--threshold",
            "--max-db",
            "--sustain",
            "--remind",
            "--include",
            "--exclude",
        ]
        .contains(&arg.as_str())
        {
            return Err(format!("unknown option '{arg}'"));
        }
        let value = it.next().ok_or(format!("{arg} needs a value"))?;
        let number = |min: f64, max: f64| {
            value
                .parse::<f64>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or(format!("{arg} must be a number from {min} to {max}"))
        };
        match arg.as_str() {
            "--threshold" => cfg.threshold = number(40.0, 130.0)?,
            "--max-db" => cfg.max_db = number(60.0, 140.0)?,
            "--sustain" => cfg.sustain = Duration::from_secs_f64(number(0.0, 3600.0)?),
            "--remind" => cfg.remind = Duration::from_secs_f64(number(1.0, 1440.0)? * 60.0),
            _ if value.is_empty() => return Err(format!("{arg} must not be empty")),
            "--include" => cfg.include.push(value.clone()),
            _ => cfg.exclude.push(value.clone()),
        }
    }
    Ok((command.unwrap_or_else(|| "run".into()), cfg))
}

fn status(cfg: &Config) -> Result<(), String> {
    let Some(out) = platform::read()? else {
        println!("No audio output device.");
        return Ok(());
    };
    let yes = |b| if b { "yes" } else { "no" };
    println!("Device:     {}", out.name);
    println!("Headphones: {}", yes(cfg.is_headphones(&out)));
    println!("Playing:    {}", yes(out.playing));
    println!("Muted:      {}", yes(out.muted));
    match (out.gain_db, cfg.level(&out)) {
        (Some(gain), Some(db)) => {
            println!("Volume:     {gain:.1} dB relative to maximum");
            println!("Estimate:   {db:.0} dB (alert at {:.0} dB)", cfg.threshold);
        }
        _ => println!("Volume:     not controlled by the OS, so this device cannot be monitored"),
    }
    Ok(())
}

fn run(cfg: &Config) -> ! {
    println!("earguard: alerting at {:.0} dB (estimated)", cfg.threshold);
    let mut monitor = Monitor::new(cfg.sustain, cfg.remind);
    let mut last_error = None;
    loop {
        match platform::read() {
            Ok(out) => {
                last_error = None;
                if let Some(db) = monitor.update(cfg.reading(out.as_ref()), Instant::now()) {
                    let name = out.map(|o| o.name).unwrap_or_default();
                    let body = monitor::message(&name, db);
                    println!("ALERT: {body}");
                    if let Err(e) = notify::send(&body) {
                        eprintln!("earguard: {e}");
                    }
                }
            }
            // The audio server may be restarting: keep going, log each error once.
            Err(e) => {
                if last_error.as_ref() != Some(&e) {
                    eprintln!("earguard: {e}");
                }
                last_error = Some(e);
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = parse_args(&args).and_then(|(command, cfg)| match command.as_str() {
        "help" => {
            println!("{HELP}");
            Ok(())
        }
        "run" => run(&cfg),
        "status" => status(&cfg),
        "test-notify" => notify::send("This is what an earguard alert looks like."),
        "install" => {
            // The service reruns us with the same options, minus the command.
            let options: Vec<String> = {
                let i = command_index(&args);
                args.iter()
                    .enumerate()
                    .filter(|(n, _)| *n != i)
                    .map(|(_, a)| a.clone())
                    .collect()
            };
            service::install(&options)
        }
        "uninstall" => service::uninstall(),
        other => Err(format!("unknown command '{other}' (try --help)")),
    });
    if let Err(e) = result {
        eprintln!("earguard: {e}");
        std::process::exit(1);
    }
}

/// Position of the command. Every option takes exactly one value.
fn command_index(args: &[String]) -> usize {
    let mut i = 0;
    while i < args.len() && args[i].starts_with('-') {
        i += 2;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    fn output() -> Output {
        Output {
            name: "HD 350BT".into(),
            headphones: true,
            playing: true,
            muted: false,
            gain_db: Some(-10.0),
        }
    }

    #[test]
    fn parses_arguments() {
        let (cmd, cfg) = parse_args(&args("--threshold 80 status --include dac")).unwrap();
        assert_eq!((cmd.as_str(), cfg.threshold), ("status", 80.0));
        assert_eq!(cfg.include, ["dac"]);
        assert_eq!(parse_args(&[]).unwrap().0, "run");
        for bad in [
            "--threshold",
            "--threshold x",
            "--threshold NaN",
            "--nope 1",
            "run status",
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_command_after_options() {
        assert_eq!(command_index(&args("--include install install")), 2);
        assert_eq!(command_index(&args("install --threshold 80")), 0);
    }

    #[test]
    fn classifies_output() {
        let mut cfg = parse_args(&[]).unwrap().1;
        assert_eq!(cfg.reading(Some(&output())), Reading::Loud(90.0));
        assert_eq!(
            cfg.reading(Some(&Output {
                muted: true,
                ..output()
            })),
            Reading::Paused
        );
        assert_eq!(
            cfg.reading(Some(&Output {
                playing: false,
                ..output()
            })),
            Reading::Paused
        );
        assert_eq!(
            cfg.reading(Some(&Output {
                gain_db: Some(-20.0),
                ..output()
            })),
            Reading::Safe
        );
        assert_eq!(
            cfg.reading(Some(&Output {
                gain_db: None,
                ..output()
            })),
            Reading::Safe
        );
        let speaker = Output {
            headphones: false,
            ..output()
        };
        assert_eq!(cfg.reading(Some(&speaker)), Reading::Safe);
        cfg.include.push("hd 350".into());
        assert_eq!(cfg.reading(Some(&speaker)), Reading::Loud(90.0));
        cfg.exclude.push("350bt".into());
        assert_eq!(cfg.reading(Some(&output())), Reading::Safe);
    }
}
