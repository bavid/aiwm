//! RAII guard that ends every process it was given, and what those started.
//!
//! - **Windows:** a Job Object with `KILL_ON_JOB_CLOSE`, so the system itself
//!   ends the processes when the last handle closes — even after a crash.
//! - **Unix:** each child leads its own process group ([`lead_own_group`]), and
//!   dropping the guard ends those groups. After a crash of AIWM itself nobody
//!   does that; a container or systemd unit cleans up in that case.

use crate::{CoreError, Result};

fn job_err(msg: impl std::fmt::Display) -> CoreError {
    CoreError::Runtime {
        runtime: "supervisor".into(),
        message: msg.to_string(),
    }
}

#[cfg(windows)]
mod imp {
    use super::{job_err, Result};
    use win32job::{ExtendedLimitInfo, Job};

    /// Owns a job object configured to kill its processes on close.
    /// `win32job::Job` is already `Send + Sync`, so no `unsafe impl` is needed.
    #[derive(Debug)]
    pub struct JobObject {
        job: Job,
    }

    impl JobObject {
        pub fn new() -> Result<Self> {
            let mut info = ExtendedLimitInfo::new();
            info.limit_kill_on_job_close();
            let job = Job::create_with_limit_info(&info)
                .map_err(|e| job_err(format!("create job object: {e}")))?;
            Ok(Self { job })
        }

        pub fn assign_child(&self, child: &tokio::process::Child) -> Result<()> {
            let handle = child
                .raw_handle()
                .ok_or_else(|| job_err("child process has no handle (already exited?)"))?;
            self.job
                .assign_process(handle as isize)
                .map_err(|e| job_err(format!("assign process to job object: {e}")))
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::sync::{Mutex, PoisonError};

    use rustix::process::{kill_process_group, Pid, Signal};

    use super::{job_err, Result};

    /// The process groups to end on drop.
    #[derive(Debug, Default)]
    pub struct JobObject {
        groups: Mutex<Vec<Pid>>,
    }

    impl JobObject {
        pub fn new() -> Result<Self> {
            Ok(Self::default())
        }

        pub fn assign_child(&self, child: &tokio::process::Child) -> Result<()> {
            let pid = child
                .id()
                .and_then(|id| i32::try_from(id).ok().and_then(Pid::from_raw))
                .ok_or_else(|| job_err("child process has no PID (already exited?)"))?;
            self.groups
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(pid);
            Ok(())
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            let groups = self
                .groups
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner);
            for group in groups.drain(..) {
                // Already gone is the normal case after a clean stop.
                let _ = kill_process_group(group, Signal::KILL);
            }
        }
    }
}

/// Call before spawning a child that goes into a [`JobObject`]: on Unix it
/// makes the child the leader of its own process group, so that everything it
/// starts can be ended with it. Windows needs nothing.
#[cfg_attr(windows, allow(clippy::needless_pass_by_ref_mut, unused_variables))]
pub fn lead_own_group(cmd: &mut tokio::process::Command) {
    #[cfg(unix)]
    cmd.process_group(0);
}

pub use imp::JobObject;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{lead_own_group, JobObject};
    use crate::runtime::test_process::{pid_alive, sleeper};

    #[tokio::test]
    async fn dropping_the_job_kills_assigned_processes() {
        let (program, args) = sleeper();
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args).stdout(std::process::Stdio::null());
        lead_own_group(&mut cmd);
        let mut child = cmd.spawn().expect("spawn");
        let pid = child.id().expect("pid");

        let job = JobObject::new().unwrap();
        job.assign_child(&child).unwrap();
        assert!(pid_alive(pid), "child should be running after assignment");

        drop(job);
        tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("the child survived the job closing")
            .unwrap();
    }

    /// The point of the group: a grandchild must not outlive the job either.
    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_the_job_kills_grandchildren() {
        use tokio::io::{AsyncBufReadExt as _, BufReader};

        let mut cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", "sleep 3600 & echo $!; wait"])
            .stdout(std::process::Stdio::piped());
        lead_own_group(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .await
            .unwrap();
        let grandchild: u32 = line.trim().parse().unwrap();
        let job = JobObject::new().unwrap();
        job.assign_child(&child).unwrap();
        assert!(pid_alive(grandchild));

        drop(job);
        let _ = child.wait().await;
        for _ in 0..100 {
            if !pid_alive(grandchild) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the grandchild survived");
    }
}
