use crate::config::StartUpApp;
use anyhow::Result;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};
use window_app_toggle::config::AppConfig;
use window_core::WinId;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const WINDOW_TIMEOUT: Duration = Duration::from_secs(15);

/// OS operations needed by the state machine. Implementations must match the
/// complete executable path and must not force-kill a process.
pub trait Platform {
    fn processes(&mut self, exe: &Path) -> Result<Vec<u32>>;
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
    Closing { deadline: Instant },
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
            .any(|job| matches!(&job.phase, Phase::Closing { .. } | Phase::Launching { .. }))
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
                Ok(mut pids) => {
                    pids.sort_unstable();
                    pids.dedup();
                    match p.close_processes(&app.app.exe, &pids) {
                        Ok(()) => {
                            job.phase = Phase::Closing {
                                deadline: now + CLOSE_TIMEOUT,
                            };
                        }
                        Err(error) => events.push(failure(
                            name,
                            format!("cannot close safely; leaving it running: {error:#}"),
                        )),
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
                Phase::Closing { deadline } => {
                    let running = match p.processes(&job.app.app.exe) {
                        Ok(running) => running,
                        Err(error) => {
                            job.phase = Phase::Failed;
                            events.push(failure(
                                &job.name,
                                format!(
                                    "cannot verify that it closed; restart cancelled: {error:#}"
                                ),
                            ));
                            continue;
                        }
                    };
                    if !running.is_empty() {
                        if now >= deadline {
                            job.phase = Phase::Failed;
                            events.push(failure(
                                &job.name,
                                "safe close timed out with matching processes still running; restart cancelled and no copy was started"
                                    .into(),
                            ));
                        }
                        continue;
                    }
                    launch(p, job, now, &mut events);
                }
                Phase::Launching { deadline } => {
                    let window = p
                        .app_windows(&job.app.app.exe)
                        .into_iter()
                        .filter(|window| !job.baseline.contains(window))
                        .find(|window| p.is_zonable(*window));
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
    struct Mock {
        pids: Vec<u32>,
        windows: Vec<WinId>,
        launches: usize,
        closes: usize,
        fail_query: bool,
        fail_close: bool,
    }

    impl Platform for Mock {
        fn processes(&mut self, _exe: &Path) -> Result<Vec<u32>> {
            anyhow::ensure!(!self.fail_query, "query denied");
            Ok(self.pids.clone())
        }

        fn close_processes(&mut self, _exe: &Path, _pids: &[u32]) -> Result<()> {
            anyhow::ensure!(!self.fail_close, "application has no closable main window");
            self.closes += 1;
            Ok(())
        }

        fn launch(&mut self, _app: &AppConfig) -> Result<()> {
            self.launches += 1;
            Ok(())
        }

        fn app_windows(&mut self, _exe: &Path) -> Vec<WinId> {
            self.windows.clone()
        }

        fn is_zonable(&mut self, id: WinId) -> bool {
            id != 99
        }
    }

    fn app() -> StartUpApp {
        StartUpApp {
            app: AppConfig {
                exe: PathBuf::from(r"C:\Tools\app.exe"),
                command: PathBuf::from(r"C:\Tools\app.exe"),
                args: Vec::new(),
            },
            place: None,
            desktop: None,
        }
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
        assert_eq!(p.launches, 1);
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        assert_eq!(p.launches, 1);
        p.windows.push(10);
        let events = state.tick_at(&mut p, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 10, .. }]
        ));
        assert!(state.tick_at(&mut p, now).is_empty());
        assert!(!state.is_busy());
    }

    #[test]
    fn closes_original_pids_before_restarting_and_ignores_baseline_windows() {
        let mut p = Mock {
            pids: vec![20, 10],
            windows: vec![5],
            ..Mock::default()
        };
        let mut state = StartUp::default();
        let now = Instant::now();
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        assert_eq!(p.closes, 1);
        assert_eq!(p.launches, 0);
        p.windows.push(6);
        assert!(state.tick_at(&mut p, now).is_empty());
        p.pids.clear();
        assert!(state.tick_at(&mut p, now).is_empty());
        assert_eq!(p.launches, 1);
        let events = state.tick_at(&mut p, now);
        assert!(matches!(
            events.as_slice(),
            [Event::Ready { window: 6, .. }]
        ));
    }

    #[test]
    fn close_waits_for_every_matching_process_not_only_the_originals() {
        let mut p = Mock {
            pids: vec![10],
            ..Mock::default()
        };
        let mut state = StartUp::default();
        let now = Instant::now();
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        p.pids = vec![20];
        assert!(state.tick_at(&mut p, now).is_empty());
        assert_eq!(p.launches, 0);
        p.pids.clear();
        assert!(state.tick_at(&mut p, now).is_empty());
        assert_eq!(p.launches, 1);
    }

    #[test]
    fn close_timeout_or_query_failure_never_launches_a_copy() {
        for fail_query in [false, true] {
            let mut p = Mock {
                pids: vec![10],
                fail_query,
                ..Mock::default()
            };
            let mut state = StartUp::default();
            let now = Instant::now();
            let initial = state.trigger_at(&mut p, &apps(), now);
            if fail_query {
                assert_eq!(initial.len(), 1);
                assert_eq!(p.closes, 0);
                continue;
            }
            let events = state.tick_at(&mut p, now + CLOSE_TIMEOUT);
            assert!(matches!(events.as_slice(), [Event::Error(_)]));
            assert_eq!(p.launches, 0);
            assert!(!state.is_busy());
        }
    }

    #[test]
    fn close_query_failure_cancels_the_restart() {
        let mut p = Mock {
            pids: vec![10],
            ..Mock::default()
        };
        let mut state = StartUp::default();
        let now = Instant::now();
        assert!(state.trigger_at(&mut p, &apps(), now).is_empty());
        p.fail_query = true;
        let events = state.tick_at(&mut p, now);
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
        assert_eq!(p.launches, 0);
        assert!(!state.is_busy());
    }

    #[test]
    fn unsafe_close_is_left_untouched() {
        let mut p = Mock {
            pids: vec![10],
            fail_close: true,
            ..Mock::default()
        };
        let mut state = StartUp::default();
        let events = state.trigger(&mut p, &apps());
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
        assert_eq!(p.launches, 0);
    }

    #[test]
    fn empty_configuration_is_an_explicit_error() {
        let mut state = StartUp::default();
        let events = state.trigger(&mut Mock::default(), &Config::default().apps);
        assert!(matches!(events.as_slice(), [Event::Error(_)]));
    }
}
