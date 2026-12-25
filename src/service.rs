//! Start-at-login: a launchd agent on macOS, a systemd user service on Linux.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

const MAC: bool = cfg!(target_os = "macos");
const LABEL: &str = "local.earguard";

fn service_file() -> Result<PathBuf, String> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?);
    Ok(if MAC {
        home.join(format!("Library/LaunchAgents/{LABEL}.plist"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map_or(home.join(".config"), PathBuf::from)
            .join("systemd/user/earguard.service")
    })
}

fn plist(argv: &[String]) -> String {
    let args: String = argv
        .iter()
        .map(|a| {
            let a = a.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            format!("    <string>{a}</string>\n")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
</dict>
</plist>
"#
    )
}

fn unit(argv: &[String]) -> String {
    let quote = |a: &String| {
        let a = a.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$");
        format!("\"{a}\"")
    };
    let exec = argv.iter().map(quote).collect::<Vec<_>>().join(" ");
    format!(
        "[Unit]\nDescription=Headphone volume warnings\n\n\
         [Service]\nExecStart={exec}\nRestart=on-failure\nRestartSec=5\n\n\
         [Install]\nWantedBy=default.target\n"
    )
}

fn command(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{program} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

pub fn install(options: &[String]) -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| format!("cannot locate earguard: {e}"))?;
    let mut argv = vec![exe.to_string_lossy().into_owned(), "run".into()];
    argv.extend_from_slice(options);

    let file = service_file()?;
    let path = file.to_string_lossy();
    let write = |text: String| {
        fs::create_dir_all(file.parent().unwrap())
            .and_then(|()| fs::write(&file, text))
            .map_err(|e| format!("cannot write {path}: {e}"))
    };
    if MAC {
        if file.exists() {
            let _ = command("launchctl", &["unload", &path]); // replace a running copy
        }
        write(plist(&argv))?;
        command("launchctl", &["load", "-w", &path])?;
    } else {
        write(unit(&argv))?;
        command("systemctl", &["--user", "daemon-reload"])?;
        command("systemctl", &["--user", "enable", "earguard.service"])?;
        command("systemctl", &["--user", "restart", "earguard.service"])?;
    }
    println!("Installed and started: {path}");
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    let file = service_file()?;
    if !file.exists() {
        println!("Not installed.");
        return Ok(());
    }
    let path = file.to_string_lossy();
    if MAC {
        command("launchctl", &["unload", "-w", &path])?;
    } else {
        command("systemctl", &["--user", "disable", "--now", "earguard.service"])?;
    }
    fs::remove_file(&file).map_err(|e| format!("cannot remove {path}: {e}"))?;
    println!("Removed {path}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_arguments() {
        let argv = ["/a b/earguard".to_string(), "B&O 50% \"x\"".to_string()];
        assert!(plist(&argv).contains("<string>B&amp;O 50% \"x\"</string>"));
        assert!(unit(&argv).contains(r#"ExecStart="/a b/earguard" "B&O 50%% \"x\"""#));
    }
}
