//! window-tools — window management for the desktop-tools suite.
//!
//!   window-tools                    run as a daemon (window-actions.toml + feature TOMLs)
//!   window-tools --action NAME      apply one action to the foreground window
//!   window-tools --pid PID          target a process (with --action)
//!   window-tools --config PATH      use a different config file
//!   window-tools --profile DIR      use a profile directory
//!   window-tools --version

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
pub use window_core::keys;
pub use window_rectangle::geometry as layout;
mod menu;
mod platform;

#[cfg(windows)]
mod history;
mod kbdhook;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod win32;
#[cfg(target_os = "linux")]
mod x11;

use anyhow::{Context, Result};
use config::Action;
use platform::{Platform, WinId};
use std::path::PathBuf;
use std::str::FromStr;

struct Args {
    action: Option<String>,
    pid: Option<u32>,
    wait_ms: Option<u64>,
    config: Option<PathBuf>,
    version: bool,
    plugin: bool,
    _no_tray: bool,
}

fn parse_args() -> Result<Args> {
    parse_args_from(std::env::args().skip(1))
}

fn parse_args_from(mut it: impl Iterator<Item = String>) -> Result<Args> {
    let mut args = Args {
        action: None,
        pid: None,
        wait_ms: None,
        config: None,
        version: false,
        plugin: false,
        _no_tray: false,
    };
    while let Some(a) = it.next() {
        let mut split = a.splitn(2, '=');
        let (flag, inline_val) = (split.next().unwrap_or(""), split.next());
        let value = |it: &mut dyn Iterator<Item = String>| -> Result<String> {
            inline_val
                .map(str::to_string)
                .or_else(|| it.next())
                .with_context(|| format!("flag {flag} needs a value"))
        };
        match flag {
            "--action" | "-a" => args.action = Some(value(&mut it)?),
            "--pid" | "-p" => {
                args.pid = Some(value(&mut it)?.parse().context("--pid needs a number")?)
            }
            "--wait-ms" => {
                let ms = value(&mut it)?
                    .parse::<u64>()
                    .context("--wait-ms needs a number")?;
                anyhow::ensure!(ms <= 60_000, "--wait-ms must be 0..=60000");
                args.wait_ms = Some(ms);
            }
            "--config" | "-c" => args.config = Some(PathBuf::from(value(&mut it)?)),
            "--profile" => {
                let _ = value(&mut it)?;
            }
            "--plugin" => args.plugin = true,
            "--no-tray" => args._no_tray = true,
            "--version" | "-V" => args.version = true,
            "--help" | "-h" => {
                println!("window-tools [--action NAME [--pid PID] [--wait-ms N]] [--config PATH] [--profile DIR] [--plugin --no-tray]");
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown flag `{other}` (try --help)"),
        }
    }
    if args.action.is_none() {
        anyhow::ensure!(
            args.pid.is_none() && args.wait_ms.is_none(),
            "--pid and --wait-ms require --action"
        );
    }
    if args.action.is_some() {
        anyhow::ensure!(
            args.wait_ms.is_none() || args.pid.is_some(),
            "--wait-ms requires --pid"
        );
    }
    Ok(args)
}

fn ensure_one_shot(action: Action) -> Result<()> {
    if matches!(
        action,
        Action::MoveToLeft
            | Action::MoveToRight
            | Action::MoveToTop
            | Action::MoveToBottom
            | Action::MoveToTopLeft
            | Action::MoveToTopRight
            | Action::MoveToBottomLeft
            | Action::MoveToBottomRight
            | Action::MoveToCenter
            | Action::Maximize
            | Action::Minimize
            | Action::NextDisplay
            | Action::PrevDisplay
            | Action::ToggleAlwaysOnTop
            | Action::UnpinAll
            | Action::Scale
            | Action::SizerMenu
            | Action::SwitchToDesktop(_)
            | Action::MoveToDesktop(_)
            | Action::NextDesktop
            | Action::PrevDesktop
    ) {
        return Ok(());
    }
    anyhow::bail!("{action:?} requires the running daemon's persistent state")
}

fn target_for_pid<P: Platform>(p: &P, pid: u32, wait_ms: u64) -> Result<WinId> {
    let started = std::time::Instant::now();
    let wait = std::time::Duration::from_millis(wait_ms);
    loop {
        if let Some(id) = p.find_by_pid(pid) {
            return Ok(id);
        }
        anyhow::ensure!(
            started.elapsed() < wait,
            "no zonable window for PID {pid} within {wait_ms} ms"
        );
        std::thread::sleep(std::time::Duration::from_millis(50).min(wait));
    }
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .try_init();
    let args = parse_args()?;
    if args.version {
        println!("window-tools {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let cfg_path = match args.config {
        Some(p) => p,
        None => config::default_config_path()?,
    };
    let cfg = match config::load(&cfg_path) {
        Ok(cfg) => cfg,
        Err(e) => {
            #[cfg(windows)]
            if args.plugin {
                if let Ok(link) = kit::ipc::PluginLink::new() {
                    let _ = link.notify("Window — config error", format!("{e:#}"));
                }
            }
            return Err(e);
        }
    };

    // One-shot mode: `--action moveToLeft --pid 1234 --wait-ms 5000` then exit.
    if let Some(name) = args.action {
        let action = Action::from_str(&name)?;
        ensure_one_shot(action)?;
        let presets = if action == Action::SizerMenu {
            config::load_or_create_presets(
                &cfg_path.with_file_name("resize.toml"),
                include_str!("../resize.toml"),
            )
            .unwrap_or_else(|e| {
                eprintln!("warn: {e:#}");
                Vec::new()
            })
        } else {
            Vec::new()
        };
        run_one_shot(action, args.pid, args.wait_ms.unwrap_or(0), presets, &cfg)?;
        return Ok(());
    }

    if cfg.bindings.is_empty() {
        anyhow::bail!("no usable bindings in {}", cfg_path.display());
    }

    #[cfg(windows)]
    win32::run_daemon(cfg_path, cfg, args.plugin)?;
    #[cfg(target_os = "linux")]
    run_daemon_linux(cfg_path, cfg)?;
    #[cfg(not(any(windows, target_os = "linux")))]
    compile_error!("window-tools supports Windows and Linux (X11) only");
    Ok(())
}

#[cfg(windows)]
fn run_one_shot(
    action: Action,
    pid: Option<u32>,
    wait_ms: u64,
    presets: Vec<crate::layout::SizeSpec>,
    cfg: &config::Config,
) -> Result<()> {
    let p = win32::init();
    let forced = pid
        .map(|pid| target_for_pid(&p, pid, wait_ms))
        .transpose()?;
    let mut app = platform::App::new(p);
    app.set_gap(cfg.settings.gap);
    app.set_app_toggle(cfg.modules.app_toggle.clone());
    app.set_sizer(presets);
    app.apply_to(action, forced)
}

#[cfg(target_os = "linux")]
fn run_one_shot(
    action: Action,
    pid: Option<u32>,
    wait_ms: u64,
    presets: Vec<crate::layout::SizeSpec>,
    cfg: &config::Config,
) -> Result<()> {
    let p = x11::connect()?;
    let forced = pid
        .map(|pid| target_for_pid(&p, pid, wait_ms))
        .transpose()?;
    let mut app = platform::App::new(p);
    app.set_gap(cfg.settings.gap);
    app.set_app_toggle(cfg.modules.app_toggle.clone());
    app.set_sizer(presets);
    app.apply_to(action, forced)
}

#[cfg(target_os = "linux")]
fn run_daemon_linux(cfg_path: std::path::PathBuf, mut cfg: config::Config) -> Result<()> {
    use std::time::{Duration, Instant};

    let mut x = x11::connect()?;
    let failed = x.grab_bindings(&cfg.bindings);
    if let Some(msg) = config::conflict_message(&failed) {
        eprintln!("warn: {msg}");
    }
    if x.grab_count() == 0 {
        anyhow::bail!("no hotkeys could be grabbed; exiting");
    }
    let mut app = platform::App::new(x);
    app.set_gap(cfg.settings.gap);
    app.set_app_toggle(cfg.modules.app_toggle.clone());
    app.set_window_rules(&cfg.modules.rectangle, &cfg.modules.start_up);
    let presets_path = cfg_path.with_file_name("resize.toml");
    let presets = config::load_or_create_presets(&presets_path, include_str!("../resize.toml"))
        .unwrap_or_else(|e| {
            eprintln!("warn: {e:#}");
            Vec::new()
        });
    app.set_sizer(presets);
    let mut mtime = config::modified(&cfg_path);
    let mut checked = Instant::now();

    loop {
        match app.p.poll_hotkey()? {
            Some(i) => {
                let action = cfg.bindings[i].action;
                if action == Action::Quit {
                    return Ok(());
                }
                if action == Action::SizerMenu {
                    match config::load_presets(&presets_path) {
                        Ok(p) if !p.is_empty() => app.set_sizer(p),
                        Ok(_) => {
                            eprintln!("warn: resize.toml has no usable presets; keeping old")
                        }
                        Err(e) => {
                            eprintln!("warn: cannot read resize.toml, keeping old presets: {e:#}")
                        }
                    }
                }
                if let Err(e) = app.apply(action) {
                    eprintln!("warn: {action:?}: {e:#}");
                }
            }
            None => std::thread::sleep(Duration::from_millis(16)),
        }

        if checked.elapsed() < Duration::from_secs(1) {
            continue;
        }
        checked = Instant::now();
        let now = config::modified(&cfg_path);
        if now == mtime {
            continue;
        }
        mtime = now;
        let new = match config::reload(&cfg_path) {
            Ok(new) if !new.bindings.is_empty() => new,
            Ok(_) => {
                eprintln!("warn: reloaded config has no usable bindings; keeping old config");
                continue;
            }
            Err(e) => {
                eprintln!("warn: config reload failed, keeping old config: {e:#}");
                continue;
            }
        };
        let old = std::mem::replace(&mut cfg, new);
        app.p.ungrab_all();
        let failed = app.p.grab_bindings(&cfg.bindings);
        if app.p.grab_count() == 0 {
            eprintln!("warn: reloaded config grabbed no hotkeys; keeping old config");
            cfg = old;
            app.p.ungrab_all();
            let _ = app.p.grab_bindings(&cfg.bindings);
            continue;
        }
        app.set_gap(cfg.settings.gap);
        app.set_app_toggle(cfg.modules.app_toggle.clone());
        app.set_window_rules(&cfg.modules.rectangle, &cfg.modules.start_up);
        if let Some(msg) = config::conflict_message(&failed) {
            eprintln!("warn: {msg}");
        }
    }
}

#[cfg(test)]
mod args_tests {
    use super::*;

    fn parse(values: &[&str]) -> Result<Args> {
        parse_args_from(values.iter().map(|value| value.to_string()))
    }

    #[test]
    fn pid_wait_is_bounded_and_requires_an_explicit_target() {
        assert!(parse(&["--pid", "12"]).is_err());
        assert!(parse(&["--action", "moveToCenter", "--wait-ms", "10"]).is_err());
        assert!(parse(&[
            "--action",
            "moveToCenter",
            "--pid",
            "12",
            "--wait-ms",
            "60001"
        ])
        .is_err());

        let args = parse(&[
            "--action",
            "moveToCenter",
            "--pid",
            "12",
            "--wait-ms",
            "60000",
        ])
        .unwrap();
        assert_eq!(args.action.as_deref(), Some("moveToCenter"));
        assert_eq!(args.pid, Some(12));
        assert_eq!(args.wait_ms, Some(60_000));
    }
}
