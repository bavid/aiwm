//! `aiwm-cored` boots and then shuts down cleanly on an OS signal.
//!
//! Windows: `GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT)`, the one console signal
//! that can target a specific child process group. Unix: `SIGTERM`, what
//! `docker stop` and systemd send.

// Sending a console control event requires one FFI call into kernel32.
#![cfg_attr(windows, allow(unsafe_code))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use aiwm_core::config::DEFAULT_API_PORT;

#[cfg(windows)]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CTRL_BREAK_EVENT: u32 = 1;
    pub const REASON: &str = "ctrl-break";

    extern "system" {
        fn GenerateConsoleCtrlEvent(dw_ctrl_event: u32, dw_process_group_id: u32) -> i32;
    }

    pub fn prepare(cmd: &mut Command) {
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }

    pub fn ask_to_stop(pid: u32) {
        // SAFETY: plain FFI call to kernel32; both args are integers and the
        // child (its own process group, see `prepare`) shares our console.
        let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) };
        assert_ne!(sent, 0, "GenerateConsoleCtrlEvent failed");
    }
}

#[cfg(unix)]
mod platform {
    use std::process::Command;

    pub const REASON: &str = "SIGTERM";

    pub fn prepare(_cmd: &mut Command) {}

    pub fn ask_to_stop(pid: u32) {
        let status = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .expect("run kill");
        assert!(status.success());
    }
}

#[test]
fn boots_and_shuts_down_cleanly_when_asked_to() {
    boot_then_stop();
}

/// The desktop app holds the default API port while it runs; the test
/// daemon must not depend on it being free. If something else already has
/// 48160 the bind fails, which proves the same thing.
#[test]
fn boots_and_shuts_down_cleanly_while_the_default_port_is_taken() {
    let _held = TcpListener::bind(("127.0.0.1", DEFAULT_API_PORT)).ok();
    boot_then_stop();
}

/// A loopback port nothing is listening on right now: bind port 0, read what
/// the OS handed out, and release it again for the daemon to take.
fn free_loopback_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral port");
    listener
        .local_addr()
        .expect("ephemeral port address")
        .port()
}

fn boot_then_stop() {
    let data_dir = tempfile::tempdir().unwrap();

    // The port goes to the child only — never set process-wide, because the
    // config-default tests expect `AIWM_CORE_API_PORT` to be unset.
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_aiwm-cored"));
    platform::prepare(&mut cmd);
    let mut child = cmd
        .env("AIWM_DATA_DIR", data_dir.path())
        .env("AIWM_LOG", "info")
        .env("AIWM_CORE_API_PORT", free_loopback_port().to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn aiwm-cored");

    // Collect stdout on a worker; signal the main thread once the ready banner lands.
    let stdout = child.stdout.take().unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut collected = String::new();
        let mut announced = false;
        for line in BufReader::new(stdout)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if !announced && line.contains("Press Ctrl-C to stop") {
                let _ = ready_tx.send(());
                announced = true;
            }
            collected.push_str(&line);
            collected.push('\n');
        }
        collected
    });

    ready_rx
        .recv_timeout(Duration::from_secs(20))
        .expect("daemon should print its ready banner");

    // Signal handlers are installed before the banner, so this cannot race.
    platform::ask_to_stop(child.id());

    let status = wait_with_timeout(&mut child, Duration::from_secs(15));
    let output = reader.join().unwrap();

    assert!(
        status.success(),
        "expected clean exit, got {status:?}\n---\n{output}"
    );
    assert!(
        output.contains(&format!("shutdown complete ({})", platform::REASON)),
        "missing graceful-shutdown line:\n{output}"
    );
    assert!(data_dir.path().join("config.toml").is_file());
    assert!(data_dir.path().join("logs").is_dir());
}

fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> std::process::ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("aiwm-cored did not exit within {timeout:?} of the signal");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
