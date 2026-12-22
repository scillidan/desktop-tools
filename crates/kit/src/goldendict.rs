//! GoldenDict single-instance process ownership and idle shutdown.
//!
//! Each plugin owns only a process it started after observing that GoldenDict
//! was not running. Query forwarding processes never replace that owner.

use std::io;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct GoldenDict {
    state: Mutex<OwnerState>,
    reaper_running: AtomicBool,
}

impl Default for GoldenDict {
    fn default() -> Self {
        Self::new()
    }
}

impl GoldenDict {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(OwnerState::new()),
            reaper_running: AtomicBool::new(false),
        }
    }

    pub fn configure(&self, idle_exit: bool, idle_timeout: Duration) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.idle_exit = idle_exit;
        state.idle_timeout = idle_timeout;
    }

    /// Send one valid query, refreshing the owned main instance's idle timer.
    pub fn query(&'static self, executable: &str, args: &[String]) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let can_claim = state.begin_query(executable, now, process_running);
        let child = Command::new(executable).args(args).spawn()?;
        state.finish_query(child, executable, can_claim, now);
        let should_reap = state.idle_exit && state.owned.is_some();
        drop(state);

        if should_reap && !self.reaper_running.swap(true, Ordering::AcqRel) {
            std::thread::spawn(|| loop {
                std::thread::sleep(Duration::from_secs(1));
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                state.reap_idle_with(process_running);
            });
        }
        Ok(())
    }
}

trait Process {
    fn try_wait(&mut self) -> io::Result<Option<()>>;
    fn kill(&mut self) -> io::Result<()>;
    fn wait(&mut self) -> io::Result<()>;
}

impl Process for Child {
    fn try_wait(&mut self) -> io::Result<Option<()>> {
        Child::try_wait(self).map(|status| status.map(|_| ()))
    }

    fn kill(&mut self) -> io::Result<()> {
        Child::kill(self)
    }

    fn wait(&mut self) -> io::Result<()> {
        Child::wait(self).map(|_| ())
    }
}

struct OwnedGoldenDict<P = Child> {
    process: P,
    executable: String,
    last_used: Instant,
}

struct OwnerState<P = Child> {
    owned: Option<OwnedGoldenDict<P>>,
    idle_exit: bool,
    idle_timeout: Duration,
}

impl OwnerState {
    const fn new() -> Self {
        Self {
            owned: None,
            idle_exit: true,
            idle_timeout: Duration::from_secs(900),
        }
    }
}

impl<P: Process> OwnerState<P> {
    fn begin_query(
        &mut self,
        executable: &str,
        now: Instant,
        process_running: impl Fn(&str) -> io::Result<bool>,
    ) -> bool {
        if let Some(owned) = self.owned.as_mut() {
            owned.last_used = now;
        }
        self.clear_exited(&process_running);
        if self.owned.is_some() {
            return false;
        }
        // An enumeration failure is not evidence that GoldenDict is absent.
        matches!(process_running(executable), Ok(false))
    }

    fn finish_query(&mut self, process: P, executable: &str, can_claim: bool, now: Instant) {
        if can_claim && self.owned.is_none() {
            self.owned = Some(OwnedGoldenDict {
                process,
                executable: executable.to_string(),
                last_used: now,
            });
        }
        // Otherwise `child` is a query forwarder or belongs to a pre-existing
        // instance; dropping its handle never transfers ownership to us.
    }

    fn reap_idle_with(&mut self, process_running: impl Fn(&str) -> io::Result<bool>) {
        if !self.idle_exit {
            return;
        }
        if !self.clear_exited(&process_running) {
            return;
        }
        let Some(owned) = self.owned.as_mut() else {
            return;
        };
        if owned.last_used.elapsed() < self.idle_timeout {
            return;
        }
        // Keep ownership after any error so a transient failure is retried.
        if owned.process.kill().is_ok() && owned.process.wait().is_ok() {
            self.owned = None;
        }
    }

    /// Returns true only for an owner that is definitely still running.
    fn clear_exited(&mut self, process_running: &impl Fn(&str) -> io::Result<bool>) -> bool {
        let executable = {
            let Some(owned) = self.owned.as_mut() else {
                return false;
            };
            match owned.process.try_wait() {
                Ok(Some(())) => owned.executable.clone(),
                Ok(None) => return true,
                Err(_) => return false,
            }
        };
        // A forwarding child can exit while the original main instance lives.
        // Only clear the owner when no matching main process remains.
        if matches!(process_running(&executable), Ok(false)) {
            self.owned = None;
        }
        false
    }
}

fn executable_name(path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("goldendict.exe");
    if name.contains('.') {
        name.to_owned()
    } else {
        format!("{name}.exe")
    }
}

fn process_running(path: &str) -> io::Result<bool> {
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let expected = executable_name(path);
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(io::Error::other)?;
    let result: io::Result<bool> = (|| {
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe { Process32FirstW(snapshot, &mut entry) }.map_err(io::Error::other)?;
        loop {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(&expected) {
                return Ok(true);
            }
            if let Err(e) = unsafe { Process32NextW(snapshot, &mut entry) } {
                return if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
                    Ok(false)
                } else {
                    Err(io::Error::other(e))
                };
            }
        }
    })();
    let close_result = unsafe { CloseHandle(snapshot) };
    match (result, close_result) {
        (Err(e), _) => Err(e),
        (Ok(_), Err(e)) => Err(io::Error::other(e)),
        (Ok(running), Ok(())) => Ok(running),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    enum Poll {
        Running,
        Exited,
        Error,
    }

    struct FakeProcess {
        poll: Poll,
        kill_fails: bool,
        wait_fails: bool,
        poll_calls: usize,
        kill_calls: usize,
        wait_calls: usize,
    }

    impl FakeProcess {
        fn running() -> Self {
            Self {
                poll: Poll::Running,
                kill_fails: false,
                wait_fails: false,
                poll_calls: 0,
                kill_calls: 0,
                wait_calls: 0,
            }
        }
    }

    impl Process for FakeProcess {
        fn try_wait(&mut self) -> io::Result<Option<()>> {
            self.poll_calls += 1;
            match self.poll {
                Poll::Running => Ok(None),
                Poll::Exited => Ok(Some(())),
                Poll::Error => Err(io::Error::other("poll")),
            }
        }

        fn kill(&mut self) -> io::Result<()> {
            self.kill_calls += 1;
            if self.kill_fails {
                Err(io::Error::other("kill"))
            } else {
                Ok(())
            }
        }

        fn wait(&mut self) -> io::Result<()> {
            self.wait_calls += 1;
            if self.wait_fails {
                Err(io::Error::other("wait"))
            } else {
                Ok(())
            }
        }
    }

    fn state_with(process: FakeProcess) -> OwnerState<FakeProcess> {
        OwnerState {
            owned: Some(OwnedGoldenDict {
                process,
                executable: "goldendict".into(),
                last_used: Instant::now(),
            }),
            idle_exit: true,
            idle_timeout: Duration::from_secs(900),
        }
    }

    #[test]
    fn only_a_definitely_absent_process_can_be_claimed() {
        for running in [Some(true), None] {
            let mut state = OwnerState::new();
            assert!(!state.begin_query("goldendict", Instant::now(), |_| {
                match running {
                    Some(running) => Ok(running),
                    None => Err(io::Error::other("snapshot")),
                }
            }));
            assert!(state.owned.is_none());
        }
        let mut state = OwnerState::new();
        assert!(state.begin_query("goldendict", Instant::now(), |_| Ok(false)));
    }

    #[test]
    fn valid_query_refreshes_an_owned_main_instance() {
        let mut state = state_with(FakeProcess::running());
        let old = Instant::now() - Duration::from_secs(60);
        state.owned.as_mut().unwrap().last_used = old;
        let now = Instant::now();
        assert!(!state.begin_query("goldendict", now, |_| {
            panic!("an owned instance needs no process enumeration")
        }));
        assert_eq!(state.owned.as_ref().unwrap().last_used, now);
    }

    #[test]
    fn forwarding_exit_does_not_clear_main_ownership() {
        let mut process = FakeProcess::running();
        process.poll = Poll::Exited;
        let mut state = state_with(process);
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.idle_timeout = Duration::from_secs(1);
        state.reap_idle_with(|_| Ok(true));
        assert!(state.owned.is_some());
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 0);
        state.reap_idle_with(|_| Ok(false));
        assert!(state.owned.is_none());
    }

    #[test]
    fn poll_and_enumeration_errors_are_retried_without_losing_ownership() {
        let mut process = FakeProcess::running();
        process.poll = Poll::Error;
        let mut state = state_with(process);
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.idle_timeout = Duration::from_secs(1);
        state.reap_idle_with(|_| panic!("poll error must not enumerate"));
        assert_eq!(state.owned.as_ref().unwrap().process.poll_calls, 1);
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 0);

        state.owned.as_mut().unwrap().process.poll = Poll::Exited;
        state.reap_idle_with(|_| Err(io::Error::other("snapshot")));
        assert_eq!(state.owned.as_ref().unwrap().process.poll_calls, 2);
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 0);
        assert!(state.owned.is_some());
    }

    #[test]
    fn disabled_or_unexpired_idle_never_kills() {
        let mut state = state_with(FakeProcess::running());
        state.idle_exit = false;
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.idle_timeout = Duration::from_secs(1);
        state.reap_idle_with(|_| panic!("disabled idle must not inspect the child"));
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 0);

        state.idle_exit = true;
        state.owned.as_mut().unwrap().last_used = Instant::now();
        state.reap_idle_with(|_| Ok(false));
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 0);
    }

    #[test]
    fn kill_and_wait_errors_keep_owner_for_retry() {
        let mut process = FakeProcess::running();
        process.kill_fails = true;
        let mut state = state_with(process);
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.idle_timeout = Duration::from_secs(1);
        state.reap_idle_with(|_| Ok(false));
        state.reap_idle_with(|_| Ok(false));
        assert_eq!(state.owned.as_ref().unwrap().process.kill_calls, 2);

        state.owned.as_mut().unwrap().process.kill_fails = false;
        state.owned.as_mut().unwrap().process.wait_fails = true;
        state.reap_idle_with(|_| Ok(false));
        assert_eq!(state.owned.as_ref().unwrap().process.wait_calls, 1);
        assert!(state.owned.is_some());
    }

    #[test]
    fn successful_idle_kill_releases_owner() {
        let mut state = state_with(FakeProcess::running());
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.idle_timeout = Duration::from_secs(1);
        state.reap_idle_with(|_| Ok(false));
        assert!(state.owned.is_none());
    }

    #[test]
    fn process_enumeration_finds_current_test_process() {
        let path = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(process_running(&path).unwrap());
        assert!(!process_running("definitely-not-a-real-desktop-tools-process").unwrap());
    }

    #[test]
    fn idle_child_helper() {
        if std::env::var_os("DT_KIT_GOLDENDICT_TEST_IDLE_CHILD").is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn real_owned_child_honors_disable_and_timeout() {
        use std::os::windows::process::CommandExt;

        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "goldendict::tests::idle_child_helper",
                "--nocapture",
            ])
            .env("DT_KIT_GOLDENDICT_TEST_IDLE_CHILD", "1")
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let mut state = OwnerState {
            owned: Some(OwnedGoldenDict {
                process: child,
                executable: "unused-for-running-child".into(),
                last_used: Instant::now() - Duration::from_secs(60),
            }),
            idle_exit: false,
            idle_timeout: Duration::from_secs(1),
        };
        state.reap_idle_with(|_| Ok(false));
        assert!(state.owned.is_some());
        state.idle_exit = true;
        state.owned.as_mut().unwrap().last_used = Instant::now();
        state.reap_idle_with(|_| Ok(false));
        assert!(state.owned.is_some());
        state.owned.as_mut().unwrap().last_used = Instant::now() - Duration::from_secs(60);
        state.reap_idle_with(|_| Ok(false));
        assert!(state.owned.is_none());
    }
}
