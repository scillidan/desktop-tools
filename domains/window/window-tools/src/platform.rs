//! Composition-root platform interface and feature dispatch.
//!
//! Feature state machines live in their own crates; these adapters expose only
//! the narrow operations each feature needs without changing the OS backends.

use crate::config::Action;
use crate::layout::{Rect, SizeSpec};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use window_app_switch::{Switcher, SwitcherPlatform};
use window_app_toggle::{AppKind, AppToggle, AppTogglePlatform};
use window_maximize_minimize::{MaximizeMinimize, MaximizeMinimizeAction};
use window_on_top_bottom::{OnTopBottom, OnTopBottomAction};
use window_rectangle::{config::AppRule, Rectangle, RectangleAction};
use window_resize::Resize;
use window_start_up::{StartUp, StartUpConfig, StartUpEvent, StartUpPlatform};

use crate::history::History;
pub use window_core::{Monitor, WinId};
use window_core::{WindowOps, WindowQuery};
pub use window_rectangle::SizerPick;

pub trait Platform {
    /// Work areas of all monitors, in enumeration order.
    fn monitors(&self) -> Vec<Monitor>;
    /// Index into `monitors()` for the monitor nearest `id`.
    fn monitor_index(&self, id: WinId) -> usize;
    /// Monitor containing the pointer when an automatic placement is requested.
    fn current_monitor_index(&self) -> Option<usize> {
        None
    }
    fn foreground(&self) -> Option<WinId>;
    /// Last zonable foreground window remembered by a poll thread (Windows).
    fn last_active(&self) -> Option<WinId> {
        None
    }
    fn recent_active(&self) -> Option<(WinId, WinId)> {
        None
    }
    fn is_zonable(&self, id: WinId) -> bool;
    /// Unowned main windows are automatic-placement targets; owned dialogs are not.
    fn is_main_window(&self, _id: WinId) -> bool {
        true
    }
    /// Whether the handle still refers to a window, even if temporarily hidden.
    fn window_exists(&self, id: WinId) -> bool {
        self.is_zonable(id)
    }
    /// Full window rect, including invisible resize borders.
    fn window_rect(&self, id: WinId) -> Option<Rect>;
    /// Visible frame rect (DWM extended frame bounds on Windows).
    fn visible_frame(&self, id: WinId) -> Option<Rect>;
    fn move_window(&self, id: WinId, r: Rect) -> Result<()>;
    fn is_maximized(&self, id: WinId) -> bool;
    fn set_maximized(&self, id: WinId, on: bool) -> Result<()>;
    fn is_always_on_top(&self, id: WinId) -> bool;
    fn set_always_on_top(&self, id: WinId, on: bool) -> Result<()>;
    /// Windows re-asserts always-on-bottom on its bottomReassertMs timer.
    fn is_always_on_bottom(&self, _id: WinId) -> bool {
        false
    }
    fn set_always_on_bottom(&self, _id: WinId, _on: bool) -> Result<()> {
        anyhow::bail!("always-on-bottom is not supported on this platform")
    }
    fn minimize(&self, id: WinId) -> Result<()>;
    fn restore(&self, id: WinId) -> Result<()>;
    fn unpin_all(&self) -> Result<()>;
    fn same_app_windows(&self, id: WinId) -> Vec<WinId> {
        vec![id]
    }
    /// Visible windows belonging to this exact executable path.
    fn app_windows(&self, _exe: &Path) -> Vec<WinId> {
        Vec::new()
    }
    /// All top-level application windows, including minimized windows.
    fn all_windows(&self) -> Vec<WinId> {
        self.foreground().into_iter().collect()
    }
    fn window_executable(&self, _id: WinId) -> Option<PathBuf> {
        None
    }
    fn same_executable(&self, id: WinId, exe: &Path) -> bool {
        self.window_executable(id).as_deref() == Some(exe)
    }
    fn focus(&self, id: WinId) -> Result<()>;

    /// Process operations used by Start Up. They must never force-kill.
    fn processes(&self, _exe: &Path) -> Result<Vec<u32>> {
        anyhow::bail!("process inspection is not supported on this platform")
    }
    fn close_processes(&self, _exe: &Path, _pids: &[u32]) -> Result<()> {
        anyhow::bail!("safe application restart is not supported on this platform")
    }
    fn launch_app(&self, app: &window_app_toggle::config::AppConfig) -> Result<()> {
        kit::win::spawn_external(std::process::Command::new(&app.command).args(&app.args))
            .with_context(|| format!("cannot launch {}", app.command.display()))?;
        Ok(())
    }

    fn switch_desktop(&self, _n: u8) -> Result<()> {
        anyhow::bail!("virtual desktops are not supported on this platform")
    }
    fn move_to_desktop(&self, _id: WinId, _n: u8) -> Result<()> {
        anyhow::bail!("virtual desktops are not supported on this platform")
    }
    fn move_to_current_desktop(&self, _id: WinId) -> Result<()> {
        anyhow::bail!("virtual desktops are not supported on this platform")
    }
    fn next_desktop(&self) -> Result<()> {
        anyhow::bail!("virtual desktops are not supported on this platform")
    }
    fn prev_desktop(&self) -> Result<()> {
        anyhow::bail!("virtual desktops are not supported on this platform")
    }
    fn scale(&self) -> Result<()> {
        anyhow::bail!("window zoom is not supported on this platform")
    }
    fn file_dialog(&self) -> Result<()> {
        anyhow::bail!("file dialogs are not supported on this platform")
    }
    fn pick_sizer(&self, _presets: &[SizeSpec]) -> SizerPick {
        SizerPick::Unsupported
    }
    fn find_by_pid(&self, _pid: u32) -> Option<WinId> {
        None
    }
}

struct SwitcherBackend<'a, P>(&'a P);

impl<P: Platform> WindowQuery for SwitcherBackend<'_, P> {
    fn foreground(&self) -> Option<WinId> {
        self.0.foreground()
    }
    fn last_active(&self) -> Option<WinId> {
        self.0.last_active()
    }
    fn is_zonable(&self, id: WinId) -> bool {
        self.0.is_zonable(id)
    }
}

impl<P: Platform> SwitcherPlatform for SwitcherBackend<'_, P> {
    fn same_app_windows(&self, id: WinId) -> Vec<WinId> {
        self.0.same_app_windows(id)
    }
    fn focus(&self, id: WinId) -> Result<()> {
        self.0.focus(id)
    }
}

struct WindowBackend<'a, P>(&'a P);

impl<P: Platform> WindowQuery for WindowBackend<'_, P> {
    fn foreground(&self) -> Option<WinId> {
        self.0.foreground()
    }
    fn last_active(&self) -> Option<WinId> {
        self.0.last_active()
    }
    fn recent_active(&self) -> Option<(WinId, WinId)> {
        self.0.recent_active()
    }
    fn is_zonable(&self, id: WinId) -> bool {
        self.0.is_zonable(id)
    }
}

impl<P: Platform> WindowOps for WindowBackend<'_, P> {
    fn monitors(&self) -> Vec<Monitor> {
        self.0.monitors()
    }
    fn monitor_index(&self, id: WinId) -> usize {
        self.0.monitor_index(id)
    }
    fn window_rect(&self, id: WinId) -> Option<Rect> {
        self.0.window_rect(id)
    }
    fn visible_frame(&self, id: WinId) -> Option<Rect> {
        self.0.visible_frame(id)
    }
    fn move_window(&self, id: WinId, r: Rect) -> Result<()> {
        self.0.move_window(id, r)
    }
    fn is_maximized(&self, id: WinId) -> bool {
        self.0.is_maximized(id)
    }
    fn set_maximized(&self, id: WinId, on: bool) -> Result<()> {
        self.0.set_maximized(id, on)
    }
    fn is_always_on_top(&self, id: WinId) -> bool {
        self.0.is_always_on_top(id)
    }
    fn set_always_on_top(&self, id: WinId, on: bool) -> Result<()> {
        self.0.set_always_on_top(id, on)
    }
    fn is_always_on_bottom(&self, id: WinId) -> bool {
        self.0.is_always_on_bottom(id)
    }
    fn set_always_on_bottom(&self, id: WinId, on: bool) -> Result<()> {
        self.0.set_always_on_bottom(id, on)
    }
    fn minimize(&self, id: WinId) -> Result<()> {
        self.0.minimize(id)
    }
    fn restore(&self, id: WinId) -> Result<()> {
        self.0.restore(id)
    }
    fn unpin_all(&self) -> Result<()> {
        self.0.unpin_all()
    }
    fn pick_sizer(&self, presets: &[SizeSpec]) -> SizerPick {
        self.0.pick_sizer(presets)
    }
}

struct AppToggleBackend<'a, P>(&'a mut P);

impl<P: Platform> AppTogglePlatform for AppToggleBackend<'_, P> {
    fn foreground(&self) -> Option<WinId> {
        self.0.foreground()
    }
    fn last_active(&self) -> Option<WinId> {
        self.0.last_active()
    }
    fn is_zonable(&self, id: WinId) -> bool {
        self.0.is_zonable(id)
    }
    fn app_windows(&self, app: &window_app_toggle::config::AppConfig) -> Vec<WinId> {
        self.0.app_windows(&app.exe)
    }
    fn focus(&mut self, id: WinId) -> Result<()> {
        self.0.focus(id)
    }
    fn minimize(&mut self, id: WinId) -> Result<()> {
        self.0.minimize(id)
    }
}

struct StartUpBackend<'a, P>(&'a mut P);

impl<P: Platform> StartUpPlatform for StartUpBackend<'_, P> {
    fn processes(&mut self, exe: &Path) -> Result<Vec<u32>> {
        self.0.processes(exe)
    }

    fn close_processes(&mut self, exe: &Path, pids: &[u32]) -> Result<()> {
        self.0.close_processes(exe, pids)
    }

    fn launch(&mut self, app: &window_app_toggle::config::AppConfig) -> Result<()> {
        self.0.launch_app(app)
    }

    fn app_windows(&mut self, exe: &Path) -> Vec<WinId> {
        self.0.app_windows(exe)
    }

    fn is_zonable(&mut self, id: WinId) -> bool {
        self.0.is_zonable(id)
    }
}

pub struct App<P: Platform> {
    pub p: P,
    rectangle: Rectangle,
    resize: Resize,
    pins: OnTopBottom,
    window_state: MaximizeMinimize,
    switcher: Switcher,
    app_toggle: AppToggle,
    app_toggle_config: window_app_toggle::config::Config,
    rectangle_rules: BTreeMap<String, AppRule>,
    start_up: StartUp,
    start_up_config: StartUpConfig,
    seen_windows: HashSet<WinId>,
    rectangle_retries: HashMap<WinId, (RectangleAction, usize)>,
    rules_initialized: bool,
    history: History,
}

impl<P: Platform> App<P> {
    pub fn new(p: P) -> Self {
        Self {
            p,
            rectangle: Rectangle::default(),
            resize: Resize::default(),
            pins: OnTopBottom,
            window_state: MaximizeMinimize,
            switcher: Switcher::default(),
            app_toggle: AppToggle::default(),
            app_toggle_config: window_app_toggle::config::Config::default(),
            rectangle_rules: BTreeMap::new(),
            start_up: StartUp::default(),
            start_up_config: StartUpConfig::default(),
            seen_windows: HashSet::new(),
            rectangle_retries: HashMap::new(),
            rules_initialized: false,
            history: History::default(),
        }
    }

    pub fn set_gap(&mut self, gap: i32) {
        self.rectangle.set_gap(gap);
    }

    pub fn set_sizer(&mut self, presets: Vec<SizeSpec>) {
        self.resize.set_sizer(presets);
    }

    pub fn set_app_toggle(&mut self, config: window_app_toggle::config::Config) {
        self.app_toggle_config = config;
    }

    pub fn set_window_rules(
        &mut self,
        rectangle: &window_rectangle::config::RectangleConfig,
        start_up: &StartUpConfig,
    ) {
        self.rectangle_rules = rectangle.apps.clone();
        self.rectangle_retries.clear();
        // Active Start Up jobs own their original cloned configuration.
        self.start_up_config = start_up.clone();
    }

    pub fn start_up_now(&mut self) -> Vec<String> {
        if self.start_up.is_busy() {
            return Vec::new();
        }
        let events = self
            .start_up
            .trigger(&mut StartUpBackend(&mut self.p), &self.start_up_config.apps);
        self.handle_start_up_events(events).0
    }

    /// Advance Start Up first, then apply Rectangle only to other new windows.
    /// Live hidden windows stay in the baseline so showing them is not "new".
    pub fn tick_window_rules(&mut self, apply_rectangle: bool) -> Vec<String> {
        let events = self.start_up.tick(&mut StartUpBackend(&mut self.p));
        let (mut errors, start_up_windows) = self.handle_start_up_events(events);
        let current: HashSet<_> = self.p.all_windows().into_iter().collect();
        self.seen_windows
            .retain(|id| current.contains(id) || self.p.window_exists(*id));
        let previous = self.seen_windows.clone();
        self.seen_windows.extend(current.iter().copied());
        self.seen_windows.extend(start_up_windows.iter().copied());
        if !self.rules_initialized {
            self.rules_initialized = true;
            return errors;
        }
        if !apply_rectangle {
            self.rectangle_retries.clear();
            return errors;
        }

        // One bounded correction covers apps that overwrite their initial rectangle.
        for (id, (action, target)) in std::mem::take(&mut self.rectangle_retries) {
            if !current.contains(&id)
                || start_up_windows.contains(&id)
                || !self.p.is_zonable(id)
                || !self.p.is_main_window(id)
                || self.p.monitor_index(id) == target
            {
                continue;
            }
            if let Err(error) = Rectangle::place_on_monitor(
                &WindowBackend(&self.p),
                self.rectangle.gap(),
                id,
                action,
                Some(target),
            ) {
                errors.push(format!("Rectangle retry window {id}: {error:#}"));
            }
        }

        for id in current.difference(&previous).copied() {
            if start_up_windows.contains(&id)
                || !self.p.is_zonable(id)
                || !self.p.is_main_window(id)
            {
                continue;
            }
            let rule = self
                .rectangle_rules
                .iter()
                .find(|(_, rule)| self.p.same_executable(id, &rule.exe))
                .map(|(name, rule)| (name.clone(), rule.place, rule.desktop));
            if let Some((name, place, desktop)) = rule {
                let result = self.place_new_window(id, place, desktop);
                if let (Some(action), Some(target)) = (place, self.p.current_monitor_index()) {
                    self.rectangle_retries.insert(id, (action, target));
                }
                if let Err(error) = result {
                    errors.push(format!("Rectangle {name}: {error:#}"));
                }
            }
        }
        errors
    }

    fn handle_start_up_events(
        &mut self,
        events: Vec<StartUpEvent>,
    ) -> (Vec<String>, HashSet<WinId>) {
        let mut errors = Vec::new();
        let mut windows = HashSet::new();
        for event in events {
            match event {
                StartUpEvent::Ready { app, window } => {
                    windows.insert(window);
                    if let Err(error) = self.place_new_window(window, app.place, app.desktop) {
                        errors.push(format!("Start Up window {window}: {error:#}"));
                    }
                }
                StartUpEvent::Error(error) => errors.push(error),
            }
        }
        (errors, windows)
    }

    fn place_new_window(
        &mut self,
        id: WinId,
        place: Option<RectangleAction>,
        desktop: Option<window_core::DesktopTarget>,
    ) -> Result<()> {
        let desktop_result = match desktop {
            Some(window_core::DesktopTarget::Current) => self.p.move_to_current_desktop(id),
            Some(window_core::DesktopTarget::Number(n)) => self.p.move_to_desktop(id, n),
            None => Ok(()),
        };
        let place_result = if let Some(action) = place {
            Rectangle::place_on_monitor(
                &WindowBackend(&self.p),
                self.rectangle.gap(),
                id,
                action,
                self.p.current_monitor_index(),
            )
        } else {
            Ok(())
        };
        desktop_result.and(place_result)
    }

    pub fn apply(&mut self, action: Action) -> Result<()> {
        self.apply_to(action, None)
    }

    /// `forced` overrides the foreground target (for `--pid <pid>` one-shots).
    pub fn apply_to(&mut self, action: Action, forced: Option<WinId>) -> Result<()> {
        use RectangleAction as R;
        let rectangle = match action {
            Action::MoveToLeft => Some(R::MoveToLeft),
            Action::MoveToRight => Some(R::MoveToRight),
            Action::MoveToTop => Some(R::MoveToTop),
            Action::MoveToBottom => Some(R::MoveToBottom),
            Action::MoveToTopLeft => Some(R::MoveToTopLeft),
            Action::MoveToTopRight => Some(R::MoveToTopRight),
            Action::MoveToBottomLeft => Some(R::MoveToBottomLeft),
            Action::MoveToBottomRight => Some(R::MoveToBottomRight),
            Action::MoveToCenter => Some(R::MoveToCenter),
            Action::NextDisplay => Some(R::NextDisplay),
            Action::PrevDisplay => Some(R::PrevDisplay),
            Action::SwapWindows => Some(R::SwapWindows),
            _ => None,
        };
        if let Some(action) = rectangle {
            return self.rectangle.apply(
                &WindowBackend(&self.p),
                &mut self.history,
                action,
                forced,
            );
        }
        match action {
            Action::NextWindow => self.switcher.switch(&SwitcherBackend(&self.p), 1, forced),
            Action::PrevWindow => self.switcher.switch(&SwitcherBackend(&self.p), -1, forced),
            Action::SizerMenu => {
                self.rectangle.reset_cycle();
                self.resize
                    .apply(&WindowBackend(&self.p), &mut self.history, forced)
            }
            Action::Scale => self.p.scale(),
            Action::ToggleWezTerm => self.app_toggle.toggle(
                &mut AppToggleBackend(&mut self.p),
                AppKind::WezTerm,
                &self.app_toggle_config.wezterm,
            ),
            Action::ToggleDoubleCommander => self.app_toggle.toggle(
                &mut AppToggleBackend(&mut self.p),
                AppKind::DoubleCommander,
                &self.app_toggle_config.double_commander,
            ),
            Action::StartUp => {
                let errors = self.start_up_now();
                if errors.is_empty() {
                    Ok(())
                } else {
                    anyhow::bail!(errors.join("\n"))
                }
            }
            Action::ToggleAlwaysOnTop => self.pins.apply(
                &WindowBackend(&self.p),
                OnTopBottomAction::ToggleAlwaysOnTop,
                forced,
            ),
            Action::ToggleAlwaysOnBottom => self.pins.apply(
                &WindowBackend(&self.p),
                OnTopBottomAction::ToggleAlwaysOnBottom,
                forced,
            ),
            Action::UnpinAll => self.pins.apply(
                &WindowBackend(&self.p),
                OnTopBottomAction::ClearAllPins,
                forced,
            ),
            Action::Maximize => {
                self.rectangle.reset_cycle();
                self.window_state.apply(
                    &WindowBackend(&self.p),
                    &mut self.history,
                    MaximizeMinimizeAction::Maximize,
                    forced,
                )
            }
            Action::Minimize => {
                self.rectangle.reset_cycle();
                self.window_state.apply(
                    &WindowBackend(&self.p),
                    &mut self.history,
                    MaximizeMinimizeAction::Minimize,
                    forced,
                )
            }
            Action::Undo => {
                self.rectangle.reset_cycle();
                self.history.undo(&WindowBackend(&self.p))
            }
            Action::Quit => Ok(()),
            Action::Suppress => Ok(()),
            Action::FileDialog => self.p.file_dialog(),
            Action::SwitchToDesktop(n) => self.p.switch_desktop(n),
            Action::NextDesktop => self.p.next_desktop(),
            Action::PrevDesktop => self.p.prev_desktop(),
            Action::MoveToDesktop(n) => {
                let t = window_core::target(&WindowBackend(&self.p), forced)?;
                self.p.move_to_desktop(t, n)
            }
            _ => unreachable!("rectangle actions returned above"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// In-memory platform: one 1000x700 work area at (0,0), a zonable window
    /// whose rect updates on move so cycle progression is observable.
    struct Mock {
        rect: std::cell::RefCell<Rect>,
        monitors: Vec<Monitor>,
        maximized: std::cell::Cell<bool>,
        window_monitor: std::cell::Cell<usize>,
        pointer_monitor: std::cell::Cell<Option<usize>>,
        minimized: std::cell::RefCell<std::collections::HashSet<WinId>>,
        aot: std::cell::Cell<bool>,
        foreground: std::cell::Cell<WinId>,
        focused: std::cell::Cell<WinId>,
        app_windows: std::cell::RefCell<Vec<WinId>>,
        windows: std::cell::RefCell<Vec<WinId>>,
        executables: std::cell::RefCell<BTreeMap<WinId, PathBuf>>,
        owned_windows: std::cell::RefCell<HashSet<WinId>>,
        fail_desktop_moves: std::cell::Cell<bool>,
        current_desktop_moves: std::cell::RefCell<Vec<WinId>>,
        numbered_desktop_moves: std::cell::RefCell<Vec<(WinId, u8)>>,
        launches: std::cell::Cell<usize>,
    }

    impl Platform for Mock {
        fn monitors(&self) -> Vec<Monitor> {
            self.monitors.clone()
        }
        fn monitor_index(&self, _id: WinId) -> usize {
            self.window_monitor.get()
        }
        fn current_monitor_index(&self) -> Option<usize> {
            self.pointer_monitor.get()
        }
        fn foreground(&self) -> Option<WinId> {
            let id = self.foreground.get();
            (id != 0).then_some(id)
        }
        fn is_zonable(&self, _id: WinId) -> bool {
            true
        }
        fn is_main_window(&self, id: WinId) -> bool {
            !self.owned_windows.borrow().contains(&id)
        }
        fn window_rect(&self, _id: WinId) -> Option<Rect> {
            Some(*self.rect.borrow())
        }
        fn visible_frame(&self, _id: WinId) -> Option<Rect> {
            Some(*self.rect.borrow())
        }
        fn move_window(&self, _id: WinId, r: Rect) -> Result<()> {
            *self.rect.borrow_mut() = r;
            Ok(())
        }
        fn is_maximized(&self, _id: WinId) -> bool {
            self.maximized.get()
        }
        fn set_maximized(&self, _id: WinId, on: bool) -> Result<()> {
            self.maximized.set(on);
            Ok(())
        }
        fn is_always_on_top(&self, _id: WinId) -> bool {
            self.aot.get()
        }
        fn set_always_on_top(&self, _id: WinId, on: bool) -> Result<()> {
            self.aot.set(on);
            Ok(())
        }
        fn minimize(&self, id: WinId) -> Result<()> {
            self.minimized.borrow_mut().insert(id);
            Ok(())
        }
        fn restore(&self, id: WinId) -> Result<()> {
            self.minimized.borrow_mut().remove(&id);
            Ok(())
        }
        fn unpin_all(&self) -> Result<()> {
            self.aot.set(false);
            Ok(())
        }
        fn same_app_windows(&self, _id: WinId) -> Vec<WinId> {
            self.app_windows.borrow().clone()
        }
        fn app_windows(&self, _exe: &Path) -> Vec<WinId> {
            self.app_windows.borrow().clone()
        }
        fn all_windows(&self) -> Vec<WinId> {
            self.windows.borrow().clone()
        }
        fn same_executable(&self, id: WinId, exe: &Path) -> bool {
            self.executables.borrow().get(&id).map(PathBuf::as_path) == Some(exe)
        }
        fn processes(&self, _exe: &Path) -> Result<Vec<u32>> {
            Ok(Vec::new())
        }
        fn launch_app(&self, _app: &window_app_toggle::config::AppConfig) -> Result<()> {
            self.launches.set(self.launches.get() + 1);
            Ok(())
        }
        fn move_to_current_desktop(&self, id: WinId) -> Result<()> {
            if self.fail_desktop_moves.get() {
                anyhow::bail!("desktop move failed")
            }
            self.current_desktop_moves.borrow_mut().push(id);
            Ok(())
        }
        fn move_to_desktop(&self, id: WinId, n: u8) -> Result<()> {
            if self.fail_desktop_moves.get() {
                anyhow::bail!("desktop move failed")
            }
            self.numbered_desktop_moves.borrow_mut().push((id, n));
            Ok(())
        }
        fn focus(&self, id: WinId) -> Result<()> {
            self.focused.set(id);
            self.foreground.set(id);
            Ok(())
        }
    }

    fn mock() -> Mock {
        Mock {
            rect: std::cell::RefCell::new(Rect {
                l: 10,
                t: 10,
                r: 610,
                b: 410,
            }),
            monitors: vec![Monitor {
                work: Rect {
                    l: 0,
                    t: 0,
                    r: 1000,
                    b: 700,
                },
            }],
            maximized: std::cell::Cell::new(false),
            window_monitor: std::cell::Cell::new(0),
            pointer_monitor: std::cell::Cell::new(Some(0)),
            minimized: std::cell::RefCell::new(std::collections::HashSet::new()),
            aot: std::cell::Cell::new(false),
            foreground: std::cell::Cell::new(1),
            focused: std::cell::Cell::new(1),
            app_windows: std::cell::RefCell::new(vec![1]),
            windows: std::cell::RefCell::new(vec![1]),
            executables: std::cell::RefCell::new(BTreeMap::new()),
            owned_windows: std::cell::RefCell::new(HashSet::new()),
            fail_desktop_moves: std::cell::Cell::new(false),
            current_desktop_moves: std::cell::RefCell::new(Vec::new()),
            numbered_desktop_moves: std::cell::RefCell::new(Vec::new()),
            launches: std::cell::Cell::new(0),
        }
    }

    fn rectangle_rules(
        exe: &Path,
        place: RectangleAction,
    ) -> window_rectangle::config::RectangleConfig {
        window_rectangle::config::RectangleConfig {
            bindings: Vec::new(),
            settings: Default::default(),
            apps: BTreeMap::from([(
                "editor".into(),
                AppRule {
                    exe: exe.to_path_buf(),
                    place: Some(place),
                    desktop: Some(window_core::DesktopTarget::Number(2)),
                },
            )]),
        }
    }

    #[test]
    fn rectangle_rules_place_only_new_top_level_windows_once() {
        let exe = PathBuf::from(r"C:\Tools\editor.exe");
        let mut app = App::new(mock());
        app.set_window_rules(
            &rectangle_rules(&exe, RectangleAction::MoveToLeft),
            &StartUpConfig {
                bindings: Vec::new(),
                apps: BTreeMap::new(),
            },
        );
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(1).unwrap().w(), 600);
        assert!(app.p.numbered_desktop_moves.borrow().is_empty());

        app.p.windows.borrow_mut().push(2);
        app.p.executables.borrow_mut().insert(2, exe.clone());
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2).unwrap().w(), 500);
        assert_eq!(*app.p.numbered_desktop_moves.borrow(), [(2, 2)]);

        let original = Rect {
            l: 10,
            t: 10,
            r: 610,
            b: 410,
        };
        app.p.move_window(2, original).unwrap();
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2), Some(original));
        assert_eq!(app.p.numbered_desktop_moves.borrow().len(), 1);

        app.p.windows.borrow_mut().retain(|id| *id != 2);
        assert!(app.tick_window_rules(true).is_empty());
        app.p.windows.borrow_mut().push(2);
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2), Some(original));
        assert_eq!(app.p.numbered_desktop_moves.borrow().len(), 1);
    }

    #[test]
    fn rectangle_corrects_startup_overwrite_once_then_leaves_manual_moves() {
        let exe = PathBuf::from(r"C:\Tools\editor.exe");
        let original = Rect {
            l: 10,
            t: 10,
            r: 610,
            b: 410,
        };
        let mut app = App::new(mock());
        app.p.monitors.push(Monitor {
            work: Rect {
                l: 1000,
                t: 0,
                r: 2000,
                b: 700,
            },
        });
        app.set_window_rules(
            &rectangle_rules(&exe, RectangleAction::MoveToLeft),
            &StartUpConfig {
                bindings: Vec::new(),
                apps: BTreeMap::new(),
            },
        );
        assert!(app.tick_window_rules(true).is_empty());
        app.p.windows.borrow_mut().push(2);
        app.p.executables.borrow_mut().insert(2, exe);
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2).unwrap().w(), 500);

        app.p.window_monitor.set(1);
        app.p.move_window(2, original).unwrap();
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2).unwrap().w(), 500);

        app.p.move_window(2, original).unwrap();
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2), Some(original));
    }

    #[test]
    fn rectangle_skips_owned_dialogs_but_places_another_main_window() {
        let exe = PathBuf::from(r"C:\Tools\editor.exe");
        let mut app = App::new(mock());
        app.set_window_rules(
            &rectangle_rules(&exe, RectangleAction::MoveToLeft),
            &StartUpConfig {
                bindings: Vec::new(),
                apps: BTreeMap::new(),
            },
        );
        assert!(app.tick_window_rules(true).is_empty());

        app.p.windows.borrow_mut().extend([2, 3]);
        app.p.executables.borrow_mut().insert(2, exe.clone());
        app.p.executables.borrow_mut().insert(3, exe);
        app.p.owned_windows.borrow_mut().insert(2);
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(*app.p.numbered_desktop_moves.borrow(), [(3, 2)]);
    }

    #[test]
    fn desktop_failure_does_not_skip_automatic_rectangle_placement() {
        let exe = PathBuf::from(r"C:\Tools\editor.exe");
        let mut app = App::new(mock());
        app.set_window_rules(
            &rectangle_rules(&exe, RectangleAction::MoveToLeft),
            &StartUpConfig {
                bindings: Vec::new(),
                apps: BTreeMap::new(),
            },
        );
        assert!(app.tick_window_rules(true).is_empty());

        app.p.fail_desktop_moves.set(true);
        app.p.windows.borrow_mut().push(2);
        app.p.executables.borrow_mut().insert(2, exe);
        assert_eq!(app.tick_window_rules(true).len(), 1);
        assert_eq!(app.p.window_rect(2).unwrap().w(), 500);
    }

    #[test]
    fn start_up_owns_only_the_window_it_launched() {
        let exe = PathBuf::from(r"C:\Tools\editor.exe");
        let start_up = StartUpConfig {
            bindings: Vec::new(),
            apps: BTreeMap::from([(
                "editor".into(),
                window_start_up::StartUpApp {
                    app: window_app_toggle::config::AppConfig {
                        exe: exe.clone(),
                        command: exe.clone(),
                        args: Vec::new(),
                    },
                    place: Some(RectangleAction::MoveToCenter),
                    desktop: Some(window_core::DesktopTarget::Current),
                },
            )]),
        };
        let mut app = App::new(mock());
        *app.p.app_windows.borrow_mut() = Vec::new();
        app.set_window_rules(
            &rectangle_rules(&exe, RectangleAction::MoveToLeft),
            &start_up,
        );
        assert!(app.tick_window_rules(true).is_empty());
        app.apply(Action::StartUp).unwrap();
        assert_eq!(app.p.launches.get(), 1);

        app.p.windows.borrow_mut().push(2);
        *app.p.app_windows.borrow_mut() = vec![2];
        app.p.executables.borrow_mut().insert(2, exe.clone());
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(2).unwrap().l, 200);
        assert_eq!(*app.p.current_desktop_moves.borrow(), [2]);
        assert!(app.p.numbered_desktop_moves.borrow().is_empty());

        app.p
            .move_window(
                2,
                Rect {
                    l: 10,
                    t: 10,
                    r: 610,
                    b: 410,
                },
            )
            .unwrap();
        app.p.windows.borrow_mut().push(3);
        *app.p.app_windows.borrow_mut() = vec![2, 3];
        app.p.executables.borrow_mut().insert(3, exe);
        assert!(app.tick_window_rules(true).is_empty());
        assert_eq!(app.p.window_rect(3).unwrap().l, 0);
        assert_eq!(app.p.window_rect(3).unwrap().r, 500);
        assert_eq!(*app.p.numbered_desktop_moves.borrow(), [(3, 2)]);
        assert_eq!(app.p.launches.get(), 1);
    }

    #[test]
    fn cycle_progression_and_wrap() {
        let mut app = App::new(mock());
        // Same window, repeated presses: 1/2 -> 2/3 -> 1/3 -> back to 1/2.
        for expected in [500, 667, 334, 500] {
            app.apply(Action::MoveToLeft).unwrap();
            assert_eq!(app.p.window_rect(1).unwrap().w(), expected, "cycle width");
        }
        // A different direction resets the left counter: right = half again.
        app.apply(Action::MoveToRight).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().r, 1000);
        app.apply(Action::MoveToLeft).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);
    }

    #[test]
    fn changing_between_edges_and_corners_restarts_at_half() {
        let mut app = App::new(mock());
        app.apply(Action::MoveToLeft).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);

        app.apply(Action::MoveToBottomRight).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);
        app.apply(Action::MoveToBottomRight).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 667);

        app.apply(Action::MoveToLeft).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);
    }

    #[test]
    fn corner_cycles_horizontal_only() {
        let mut app = App::new(mock());
        app.apply(Action::MoveToTopLeft).unwrap();
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 0,
                t: 0,
                r: 500,
                b: 350
            }
        );
        app.apply(Action::MoveToTopLeft).unwrap(); // two thirds wide
        assert_eq!(app.p.window_rect(1).unwrap().r, 667);
    }

    #[test]
    fn maximize_toggles() {
        let mut app = App::new(mock());
        app.apply(Action::Maximize).unwrap();
        assert!(app.p.is_maximized(1));
        app.apply(Action::Maximize).unwrap();
        assert!(!app.p.is_maximized(1));
    }

    #[test]
    fn minimize_minimizes_the_target() {
        let mut app = App::new(mock());
        app.apply(Action::Minimize).unwrap();
        assert!(app.p.minimized.borrow().contains(&1));
    }

    #[test]
    fn unpin_all_clears_topmost() {
        let mut app = App::new(mock());
        app.p.aot.set(true);
        app.apply(Action::UnpinAll).unwrap();
        assert!(!app.p.aot.get());
    }

    #[test]
    fn next_window_cycles_the_foreground_app() {
        let mut app = App::new(mock());
        *app.p.app_windows.borrow_mut() = vec![1, 2, 3];

        app.apply(Action::NextWindow).unwrap();
        assert_eq!(app.p.focused.get(), 2);
        app.apply(Action::NextWindow).unwrap();
        assert_eq!(app.p.focused.get(), 3);
        app.apply(Action::NextWindow).unwrap();
        assert_eq!(app.p.focused.get(), 1);
        app.apply(Action::PrevWindow).unwrap();
        assert_eq!(app.p.focused.get(), 3);

        // Another app starts a fresh cycle instead of reusing the old list.
        app.p.foreground.set(9);
        *app.p.app_windows.borrow_mut() = vec![9, 10];
        app.apply(Action::PrevWindow).unwrap();
        assert_eq!(app.p.focused.get(), 10);
    }

    #[test]
    fn sizer_cycles_presets_without_a_popup() {
        let mut app = App::new(mock());
        app.set_sizer(vec!["500x300".parse().unwrap(), "1/2".parse().unwrap()]);

        app.apply(Action::SizerMenu).unwrap();
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 10,
                t: 10,
                r: 510,
                b: 310
            }
        );
        app.apply(Action::SizerMenu).unwrap();
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 10,
                t: 10,
                r: 510,
                b: 360
            }
        );
        // Past the last preset: wrap to the first.
        app.apply(Action::SizerMenu).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().h(), 300);
    }

    #[test]
    fn next_display_scales_to_the_target_monitor() {
        let mut app = App::new(mock());
        app.p.monitors.push(Monitor {
            work: Rect {
                l: 1000,
                t: 0,
                r: 3000,
                b: 1050,
            },
        });
        app.apply(Action::NextDisplay).unwrap();
        // 600x400 window at the 1000x700 ratio, scaled 1.5x and centered.
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 1550,
                t: 225,
                r: 2450,
                b: 825
            }
        );
    }

    #[test]
    fn other_resize_actions_restart_the_snap_cycle() {
        for interrupt in [
            Action::MoveToCenter,
            Action::NextDisplay,
            Action::SizerMenu,
            Action::Maximize,
            Action::Minimize,
        ] {
            let mut app = App::new(mock());
            app.set_sizer(vec![crate::layout::SizeSpec::Px { w: 800, h: 600 }]);
            app.apply(Action::MoveToLeft).unwrap();
            app.apply(Action::MoveToLeft).unwrap();
            assert_eq!(app.p.window_rect(1).unwrap().w(), 667);
            app.apply(interrupt).unwrap();
            app.apply(Action::MoveToLeft).unwrap();
            assert_eq!(
                app.p.window_rect(1).unwrap().w(),
                500,
                "after {interrupt:?}"
            );
        }
    }

    #[test]
    fn undo_walks_back_the_history() {
        let mut app = App::new(mock());
        let before = app.p.window_rect(1).unwrap();

        app.apply(Action::MoveToLeft).unwrap();
        let half = app.p.window_rect(1).unwrap();
        app.apply(Action::MoveToLeft).unwrap();
        let two_thirds = app.p.window_rect(1).unwrap();
        assert_eq!(two_thirds.w(), 667);

        // Multi-level: each undo restores the previous step.
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap(), half);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap(), before);

        // History exhausted: a further undo reports it instead of a silent
        // no-op, so the hotkey never looks dead.
        assert!(app.apply(Action::Undo).is_err());
        assert_eq!(app.p.window_rect(1).unwrap(), before);

        // Undo reset the cycle counter, so left snaps to one half again.
        app.apply(Action::MoveToLeft).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);
    }

    #[test]
    fn undo_restores_minimized_windows_lifo() {
        let mut app = App::new(mock());
        app.apply_to(Action::Minimize, Some(1)).unwrap();
        app.apply_to(Action::Minimize, Some(2)).unwrap();
        assert_eq!(app.p.minimized.borrow().len(), 2);

        // Last minimized comes back first.
        app.apply(Action::Undo).unwrap();
        assert!(!app.p.minimized.borrow().contains(&2));
        assert!(app.p.minimized.borrow().contains(&1));
        app.apply(Action::Undo).unwrap();
        assert!(app.p.minimized.borrow().is_empty());
    }

    #[test]
    fn undo_snaps_and_minimize_share_one_history() {
        let mut app = App::new(mock());
        let before = app.p.window_rect(1).unwrap();
        app.apply(Action::MoveToLeft).unwrap();
        app.apply_to(Action::Minimize, Some(1)).unwrap();

        // First undo re-shows the window (still at its snapped rect),
        // second undo moves it back to the pre-snap rect.
        app.apply(Action::Undo).unwrap();
        assert!(!app.p.minimized.borrow().contains(&1));
        assert_eq!(app.p.window_rect(1).unwrap().w(), 500);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.p.window_rect(1).unwrap(), before);
    }

    #[test]
    fn gap_insets_the_work_area() {
        let mut app = App::new(mock());
        app.set_gap(20);
        app.apply(Action::MoveToLeft).unwrap();
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 20,
                t: 20,
                r: 500,
                b: 680
            }
        );
        app.apply(Action::MoveToBottomRight).unwrap();
        assert_eq!(
            app.p.window_rect(1).unwrap(),
            Rect {
                l: 500,
                t: 350,
                r: 980,
                b: 680
            }
        );
    }

    #[test]
    fn no_target_window_errors() {
        struct NoTarget;
        impl Platform for NoTarget {
            fn monitors(&self) -> Vec<Monitor> {
                vec![Monitor {
                    work: Rect {
                        l: 0,
                        t: 0,
                        r: 10,
                        b: 10,
                    },
                }]
            }
            fn monitor_index(&self, _id: WinId) -> usize {
                0
            }
            fn foreground(&self) -> Option<WinId> {
                None
            }
            fn is_zonable(&self, _id: WinId) -> bool {
                false
            }
            fn window_rect(&self, _id: WinId) -> Option<Rect> {
                None
            }
            fn visible_frame(&self, _id: WinId) -> Option<Rect> {
                None
            }
            fn move_window(&self, _id: WinId, _r: Rect) -> Result<()> {
                Ok(())
            }
            fn is_maximized(&self, _id: WinId) -> bool {
                false
            }
            fn set_maximized(&self, _id: WinId, _on: bool) -> Result<()> {
                Ok(())
            }
            fn is_always_on_top(&self, _id: WinId) -> bool {
                false
            }
            fn set_always_on_top(&self, _id: WinId, _on: bool) -> Result<()> {
                Ok(())
            }
            fn minimize(&self, _id: WinId) -> Result<()> {
                Ok(())
            }
            fn restore(&self, _id: WinId) -> Result<()> {
                Ok(())
            }
            fn unpin_all(&self) -> Result<()> {
                Ok(())
            }
            fn focus(&self, _id: WinId) -> Result<()> {
                Ok(())
            }
        }
        let mut app = App::new(NoTarget);
        assert!(app.apply(Action::MoveToLeft).is_err());
    }

    #[test]
    fn swap_uses_recent_windows_without_focus_or_undo_changes() {
        use std::cell::{Cell, RefCell};
        use std::collections::BTreeMap;

        struct SwapMock {
            foreground: Cell<WinId>,
            rects: RefCell<BTreeMap<WinId, Rect>>,
        }

        impl Platform for SwapMock {
            fn monitors(&self) -> Vec<Monitor> {
                Vec::new()
            }
            fn monitor_index(&self, _id: WinId) -> usize {
                0
            }
            fn foreground(&self) -> Option<WinId> {
                Some(self.foreground.get())
            }
            fn recent_active(&self) -> Option<(WinId, WinId)> {
                Some((1, 2))
            }
            fn is_zonable(&self, id: WinId) -> bool {
                self.rects.borrow().contains_key(&id)
            }
            fn window_rect(&self, id: WinId) -> Option<Rect> {
                self.rects.borrow().get(&id).copied()
            }
            fn visible_frame(&self, id: WinId) -> Option<Rect> {
                self.window_rect(id)
            }
            fn move_window(&self, id: WinId, r: Rect) -> Result<()> {
                self.rects.borrow_mut().insert(id, r);
                Ok(())
            }
            fn is_maximized(&self, _id: WinId) -> bool {
                false
            }
            fn set_maximized(&self, _id: WinId, _on: bool) -> Result<()> {
                Ok(())
            }
            fn is_always_on_top(&self, _id: WinId) -> bool {
                false
            }
            fn set_always_on_top(&self, _id: WinId, _on: bool) -> Result<()> {
                Ok(())
            }
            fn minimize(&self, _id: WinId) -> Result<()> {
                Ok(())
            }
            fn restore(&self, _id: WinId) -> Result<()> {
                Ok(())
            }
            fn unpin_all(&self) -> Result<()> {
                Ok(())
            }
            fn focus(&self, _id: WinId) -> Result<()> {
                panic!("swap must not change foreground focus")
            }
        }

        let a = Rect {
            l: 0,
            t: 0,
            r: 400,
            b: 300,
        };
        let b = Rect {
            l: 900,
            t: 500,
            r: 1500,
            b: 800,
        };
        let p = SwapMock {
            foreground: Cell::new(1),
            rects: RefCell::new([(1, a), (2, b)].into_iter().collect()),
        };
        let mut app = App::new(p);
        app.apply(Action::SwapWindows).unwrap();
        assert_eq!(app.p.window_rect(1), Some(b));
        assert_eq!(app.p.window_rect(2), Some(a));
        assert_eq!(app.p.foreground(), Some(1));
        assert!(app.apply(Action::Undo).is_err());

        app.apply(Action::SwapWindows).unwrap();
        assert_eq!(app.p.window_rect(1), Some(a));
        assert_eq!(app.p.window_rect(2), Some(b));
        assert_eq!(app.p.foreground(), Some(1));
    }
}
