use std::process::Command;

const TITLE: &str = "Headphones too loud";

pub fn send(body: &str) -> Result<(), String> {
    let mut cmd = if cfg!(target_os = "macos") {
        // Text is passed as arguments, so device names cannot inject script.
        let mut c = Command::new("/usr/bin/osascript");
        c.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title (item 2 of argv) sound name \"Ping\"",
            "-e",
            "end run",
            "--",
            body,
            TITLE,
        ]);
        c
    } else {
        let mut c = Command::new("notify-send");
        c.args(["--app-name=earguard", "--urgency=critical", "--icon=audio-headphones", "--", TITLE, body]);
        c
    };
    let out = cmd.output().map_err(|e| {
        format!("cannot send notification via {}: {e}", cmd.get_program().to_string_lossy())
    })?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("notification failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}
