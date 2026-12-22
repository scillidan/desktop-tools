use crate::config::StartUpApp;
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};
use window_app_toggle::config::AppConfig;
use window_core::WinId;

const WINDOW_TIMEOUT: Duration = Duration::from_secs(15);

/// OS operations needed by the state machine. Implementations must match the
/// complete executable path and must not force-kill a process.
pub trait Platform {
    fn processes(&mut self, exe: &Path) -> Result<Vec<u32>>;
    /// Retained for backend compatibility; ensure-running never closes processes.
    fn close_processes(&mut self, exe: &Path, pids: &[u32]) -> Result<()>;
    fn launch(&mut self, app: &AppConfig) -> Result<()>;
    fn app_windows(&mut self, exe: &Path) -> Vec<WinId>;
    fn is_zonable(&mut self, id: WinId) -> bool;
}

#[derive(Debug)]
pub enum Event {
    Ready { app: StartUpApp, window: WinId },
    Error(String),
}

#[derive(Clone)]
enum Phase {
    Launching { deadline: Instant },
    Done,
    Failed,
}

struct Job {
    name: String,
    app: StartUpApp,
    baseline: HashSet<WinId>,
    phase: Phase,
}

#[derive(Default)]
pub struct StartUp {
    jobs: Vec<Job>,
}

impl StartUp {
    pub fn is_busy(&self) -> bool {
        self.jobs
            .iter()
            .any(|job| matches!(&job.phase, Phase::Launching { .. }))
    }

    pub fn trigger<P: Platform>(
        &mut self,
        p: &mut P,
        apps: &BTreeMap<String, StartUpApp>,
    ) -> Vec<Event> {
        self.trigger_at(p, apps, Instant::now())
    }

    pub fn tick<P: Platform>(&mut self, p: &mut P) -> Vec<Event> {
        self.tick_at(p, Instant::now())
    }

    fn trigger_at<P: Platform>(
        &mut self,
        p: &mut P,
        apps: &BTreeMap<String, StartUpApp>,
        now: Instant,
    ) -> Vec<Event> {
        if self.is_busy() {
            return Vec::new();
        }
        self.jobs.clear();
        if apps.is_empty() {
            return vec![Event::Error("no Start Up applications configured".into())];
        }
        let mut events = Vec::new();
        for (name, app) in apps {
            let baseline = p.app_windows(&app.app.exe).into_iter().collect();
            let mut job = Job {
                name: name.clone(),
                app: app.clone(),
                baseline,
                phase: Phase::Failed,
            };
            match p.processes(&app.app.exe) {
                Err(error) => events.push(failure(
                    name,
                    format!("cannot inspect running processes: {error:#}"),
                )),
                Ok(pids) if pids.is_empty() => launch(p, &mut job, now, &mut events),
                Ok(_) => {
                    let window = p
                        .app_windows(&app.app.exe)
                        .into_iter()
                        .filter(|window| p.is_zonable(*window))
                        .min();
                    if let Some(window) = window {
                        job.phase = Phase::Done;
                        events.push(Event::Ready {
                            app: app.clone(),
                            window,
                        });
                    } else {
                        events.push(failure(
                            name,
                            "matching process is running but has no usable main window; not launching a duplicate"
                                .into(),
                        ));
                    }
                }
            }
            self.jobs.push(job);
        }
        events
    }

    fn tick_at<P: Platform>(&mut self, p: &mut P, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        for job in &mut self.jobs {
            match job.phase.clone() {
                Phase::Launching { deadline } => {
                    let window = p
                        .app_windows(&job.app.app.exe)
                        .into_iter()
                        .filter(|window| !job.baseline.contains(window))
                        .filter(|window| p.is_zonable(*window))
                        .min();
                    if let Some(window) = window {
                        job.phase = Phase::Done;
                        events.push(Event::Ready {
                            app: job.app.clone(),
                            window,
                        });
                    } else if now >= deadline {
                        job.phase = Phase::Failed;
                        events.push(failure(
                            &job.name,
                            "application started but no usable main window appeared in 15 s".into(),
                        ));
                    }
                }
                Phase::Done | Phase::Failed => {}
            }
        }
        events
    }
}

fn failure(name: &str, message: String) -> Event {
    Event::Error(format!("Start Up {name}: {message}"))
}

fn launch<P: Platform>(p: &mut P, job: &mut Job, now: Instant, events: &mut Vec<Event>) {
    match p.launch(&job.app.app) {
        Ok(()) => {
            job.phase = Phase::Launching {
                deadline: now + WINDOW_TIMEOUT,
            };
        }
        Err(error) => {
            job.phase = Phase::Failed;
            events.push(failure(&job.name, format!("launch failed: {error:#}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::path::PathBuf;

    #[derive(Default)]
    struct MockApp {
        pids: Vec<u32>,
        windows: Vec<WinId>,
        launches: usize,
        closes: usize,
        fail_query: bool,
        fail_launch: bool,
    }

    #[derive(Default)]
    struct Mock {
        apps: BTreeMap<PathBuf, MockApp>,
    }

    impl Mock {
        fn app(&mut self, exe: &Path) -> &mut MockApp {
            self.apps.entry(exe.to_path_buf()).or_default()
        }
    }

    impl Platform for Mock {
        fn processes(&mut self, exe: &Path) -> Result<Vec<u32>> {
            let app = self.app(exe);
            anyhow::ensure!(!app.fail_query, "query denied");
            Ok(app.pids.clone())
        }

        fn close_processes(&mut self, exe: &Path, _pids: &[u32]) -> Result<()> {
            self.app(exe).closes += 1;
            Ok(())
        }

        fn launch(&mut self, config: &AppConfig) -> Result<()> {
            let app = self.app(&config.exe);
            app.launches += 1;
            anyhow::ensure!(!app.fail_launch, "launch failed");
            app.pids = vec![100];
            Ok(())
        }

        fn app_windows(&mut self, exe: &Path) -> Vec<WinId> {
            self.app(exe).windows.clone()
        }

        fn is_zonable(&mut self, id: WinId) -> bool {
            id != 99
        }
    }

    fn app_at(exe: &str) -> StartUpApp {
        StartUpApp {
            app: AppConfig {
                exe: PathBuf::from(exe),
                command: PathBuf::from(exe),
                args: Vec::new(),
            },
            place: None,
            desktop: None,
        }
    }

    fn app() -> StartUpApp {
        app_at(r"C:\Tools\app.exe")
    }

    fn apps() -> BTreeMap<String, StartUpApp> {
        BTreeMap::from([("editor".into(), app())])
    }

    #[test]
    fn starts_once_and_ignores_repeat_while_waiting() {
        let mut p = Mock::default();
        let mut state = StartUp::default();
        let now = Instant::now();
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        assert_eq!(p.app(&app().app.exe).launches, 1);
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        assert_eq!(p.app(&app().app.exe).launches, 1);
        p.app(&app().app.exe).windows.push(10);
        let events = state.tick_at(&mut p, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 10, .. }]
        ));
        assert!(state.tick_at(&mut p, now).is_empty());
        assert!(!state.is_busy());
    }

    #[test]
    fn running_application_is_reused_without_close_or_launch() {
        let app = app();
        let mut p = Mock::default();
        p.app(&app.app.exe).pids = vec![20, 10, 20];
        p.app(&app.app.exe).windows = vec![12, 99, 10];
        let mut state = StartUp::default();
        let now = Instant::now();

        for _ in 0..2 {
            let events = state.trigger_at(&mut p, &apps(), now);
            assert!(matches!(
                events.as_slice(),
                [Event::Ready { window: 10, .. }]
            ));
            assert_eq!(p.app(&app.app.exe).launches, 0);
            assert_eq!(p.app(&app.app.exe).closes, 0);
        }
    }

    #[test]
    fn running_application_without_usable_window_is_not_duplicated() {
        let app = app();
        let mut p = Mock::default();
        p.app(&app.app.exe).pids = vec![10, 20];
        p.app(&app.app.exe).windows = vec![99];
        let mut state = StartUp::default();

        let events = state.trigger(&mut p, &apps());

        assert!(matches!(events.as_slice(), [Event::Error(_)]));
        assert_eq!(p.app(&app.app.exe).launches, 0);
        assert_eq!(p.app(&app.app.exe).closes, 0);
        assert!(!state.is_busy());
    }

    #[test]
    fn second_batch_reuses_done_job_and_retries_failed_job() {
        let done = app_at(r"C:\Tools\done.exe");
        let failed = app_at(r"C:\Tools\failed.exe");
        let apps = BTreeMap::from([
            ("done".into(), done.clone()),
            ("failed".into(), failed.clone()),
        ]);
        let mut p = Mock::default();
        p.app(&failed.app.exe).fail_query = true;
        let mut state = StartUp::default();
        let now = Instant::now();

        let events = state.trigger_at(&mut p, &apps, now);
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
        assert_eq!(p.app(&done.app.exe).launches, 1);
        assert_eq!(p.app(&failed.app.exe).launches, 0);
        p.app(&done.app.exe).windows.push(10);
        let events = state.tick_at(&mut p, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 10, .. }]
        ));
        assert!(!state.is_busy());

        p.app(&failed.app.exe).fail_query = false;
        let events = state.trigger_at(&mut p, &apps, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 10, .. }]
        ));
        assert_eq!(p.app(&done.app.exe).launches, 1);
        assert_eq!(p.app(&done.app.exe).closes, 0);
        assert_eq!(p.app(&failed.app.exe).launches, 1);
        assert!(state.is_busy());

        assert!(state.trigger_at(&mut p, &apps, now).is_empty());
        assert_eq!(p.app(&done.app.exe).launches, 1);
        assert_eq!(p.app(&failed.app.exe).launches, 1);
        p.app(&failed.app.exe).windows.push(20);
        let events = state.tick_at(&mut p, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 20, .. }]
        ));
        assert!(!state.is_busy());
    }

    #[test]
    fn launch_ignores_windows_that_predate_the_batch() {
        let app = app();
        let mut p = Mock::default();
        p.app(&app.app.exe).windows.push(5);
        let mut state = StartUp::default();
        let now = Instant::now();

        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        p.app(&app.app.exe).windows.push(6);
        let events = state.tick_at(&mut p, now);

        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 6, .. }]
        ));
    }

    #[test]
    fn launch_failure_is_reported_and_can_be_retried() {
        let app = app();
        let mut p = Mock::default();
        p.app(&app.app.exe).fail_launch = true;
        let mut state = StartUp::default();

        let events = state.trigger(&mut p, &apps());
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
        assert_eq!(p.app(&app.app.exe).launches, 1);
        assert!(!state.is_busy());

        p.app(&app.app.exe).fail_launch = false;
        assert!(state.trigger(&mut p, &apps()).is_empty());
        assert_eq!(p.app(&app.app.exe).launches, 2);
    }

    #[test]
    fn empty_configuration_is_an_explicit_error() {
        let mut state = StartUp::default();
        let events = state.trigger(&mut Mock::default(), &Config::default().apps);
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
    }
}
