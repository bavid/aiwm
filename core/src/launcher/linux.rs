//! Finding a terminal emulator on a Linux desktop. There is no standard way to
//! open one, so this knows the common ones and how each takes a command.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use tokio::process::Command;

use super::{spawn_err, SpawnSpec};
use crate::Result;

/// Keeps the window open after the program ends, so an error stays readable.
/// The program and its arguments arrive as `$@`, never as shell text.
const HOLD_OPEN: &str =
    r#""$@"; code=$?; echo; echo "[ended with code $code] press Enter to close"; read -r _"#;

/// Name of the program, and the arguments that come before the command.
const TERMINALS: [(&str, &[&str]); 8] = [
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("xfce4-terminal", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("x-terminal-emulator", &["-e"]),
    ("xterm", &["-e"]),
];

pub(super) fn terminal_command(spec: &SpawnSpec) -> Result<Command> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let has_display = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if !has_display {
        return Err(spawn_err(
            "this computer has no desktop to open a terminal on (a server or container)",
        ));
    }
    let Some((terminal, before)) = find_terminal(&path) else {
        return Err(spawn_err(
            "no terminal program found — install one, for example `xterm`",
        ));
    };
    let mut cmd = Command::new(terminal);
    cmd.args(before)
        .args(["sh", "-c", HOLD_OPEN, "aiwm"])
        .arg(&spec.program)
        .args(&spec.args);
    Ok(cmd)
}

fn find_terminal(path: &OsStr) -> Option<(PathBuf, &'static [&'static str])> {
    TERMINALS.iter().find_map(|(name, before)| {
        std::env::split_paths(path)
            .map(|dir: PathBuf| dir.join(Path::new(name)))
            .find(|p| p.is_file())
            .map(|p| (p, *before))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_known_terminal_on_the_path_is_used() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(find_terminal(tmp.path().as_os_str()), None);
        std::fs::write(tmp.path().join("xterm"), "").unwrap();
        std::fs::write(tmp.path().join("kitty"), "").unwrap();
        let (terminal, before) = find_terminal(tmp.path().as_os_str()).unwrap();
        assert!(terminal.ends_with("kitty") && before.is_empty());
    }

    /// Arguments must reach the program as they are, never through the shell.
    #[test]
    fn arguments_are_not_read_as_shell_text() {
        let out = std::process::Command::new("sh")
            .args(["-c", HOLD_OPEN, "aiwm", "printf", "%s", "a b; $(id) 'x'"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("a b; $(id) 'x'"), "{text}");
    }
}
