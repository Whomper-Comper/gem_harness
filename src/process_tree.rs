use std::time::{Duration, Instant};

#[cfg(windows)]
mod imp {
    use anyhow::{Result, anyhow};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, WaitForSingleObject,
    };

    /// Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so that
    /// dropping or terminating the job reliably kills the entire descendant process tree.
    pub struct ProcessJob {
        handle: HANDLE,
    }

    // Windows HANDLE is an opaque kernel object handle safe to send across threads.
    unsafe impl Send for ProcessJob {}
    unsafe impl Sync for ProcessJob {}

    impl ProcessJob {
        pub fn new() -> Result<Self> {
            unsafe {
                let handle = CreateJobObjectW(null_mut(), null_mut());
                if handle.is_null() {
                    return Err(anyhow!("CreateJobObjectW failed"));
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &mut info as *mut _ as *mut c_void,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return Err(anyhow!("SetInformationJobObject failed"));
                }
                Ok(Self { handle })
            }
        }

        pub fn assign_pid(&self, pid: u32) -> Result<()> {
            unsafe {
                let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if proc_handle.is_null() {
                    return Err(anyhow!("OpenProcess({pid}) failed"));
                }
                let ok = AssignProcessToJobObject(self.handle, proc_handle);
                CloseHandle(proc_handle);
                if ok == 0 {
                    return Err(anyhow!("AssignProcessToJobObject({pid}) failed"));
                }
                Ok(())
            }
        }

        pub fn terminate(&self) {
            unsafe {
                if !self.handle.is_null() {
                    TerminateJobObject(self.handle, 1);
                }
            }
        }
    }

    impl Drop for ProcessJob {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() {
                    CloseHandle(self.handle);
                    self.handle = null_mut();
                }
            }
        }
    }

    pub fn kill_process_tree(pid: u32) {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    pub fn wait_pid_exit(pid: u32, timeout: Duration) -> bool {
        unsafe {
            let proc_handle = OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if proc_handle.is_null() {
                return true; // Process no longer exists
            }
            let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            let wait_res = WaitForSingleObject(proc_handle, ms);
            let mut exit_code: u32 = 0;
            let exited = wait_res == WAIT_OBJECT_0
                || (GetExitCodeProcess(proc_handle, &mut exit_code) != 0
                    && exit_code != STILL_ACTIVE as u32);
            CloseHandle(proc_handle);
            exited
        }
    }

    pub async fn wait_until_file_unlocked(path: &std::path::Path, timeout: Duration) {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if !path.exists() {
                return;
            }
            // Attempt exclusive open or deletion of Chromium's lockfile marker
            if std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::Result;
    use std::time::Duration;

    pub struct ProcessJob;

    impl ProcessJob {
        pub fn new() -> Result<Self> {
            Ok(Self)
        }
        pub fn assign_pid(&self, _pid: u32) -> Result<()> {
            Ok(())
        }
        pub fn terminate(&self) {}
    }

    pub fn kill_process_tree(pid: u32) {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    pub fn wait_pid_exit(_pid: u32, _timeout: Duration) -> bool {
        true
    }

    pub async fn wait_until_file_unlocked(_path: &std::path::Path, _timeout: Duration) {}
}

pub use imp::{ProcessJob, kill_process_tree, wait_pid_exit, wait_until_file_unlocked};

pub async fn wait_pid_exit_async(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    tokio::task::spawn_blocking(move || {
        let remaining = deadline.saturating_duration_since(Instant::now());
        wait_pid_exit(pid, remaining)
    })
    .await
    .unwrap_or(false)
}
