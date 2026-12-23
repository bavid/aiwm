//! Harmless long-running processes for tests, per platform.

/// A program that does nothing for an hour, and its arguments.
pub(crate) fn sleeper() -> (&'static str, &'static [&'static str]) {
    if cfg!(windows) {
        ("ping", &["-n", "3600", "127.0.0.1"])
    } else {
        ("sleep", &["3600"])
    }
}

#[cfg(windows)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    // `tasklist` is always present on Windows.
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .expect("run tasklist");
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

#[cfg(unix)]
pub(crate) fn pid_alive(pid: u32) -> bool {
    crate::training::process::running_image(pid).is_some()
}
