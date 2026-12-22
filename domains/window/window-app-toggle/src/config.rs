use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use window_core::{Binding, Combo};

use crate::AppKind;

pub const DEFAULT_CONFIG: &str = include_str!("../window-app-toggle.toml");

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub exe: PathBuf,
    pub command: PathBuf,
    pub args: Vec<String>,
}

impl AppConfig {
    pub fn missing_executable(&self) -> Option<&Path> {
        if !kit::config::is_executable_name(&self.exe) && !self.exe.is_file() {
            Some(&self.exe)
        } else if find_executable(&self.command).is_none() {
            Some(&self.command)
        } else {
            None
        }
    }
}

fn find_executable(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if !kit::config::is_executable_name(path) {
        return None;
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(path))
            .find(|candidate| candidate.is_file())
    })
}

#[derive(Clone, Debug)]
pub struct Config {
    pub bindings: Vec<Binding<AppKind>>,
    pub wezterm: AppConfig,
    pub double_commander: AppConfig,
}

impl Default for Config {
    fn default() -> Self {
        parse(DEFAULT_CONFIG).expect("default app-toggle config")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default)]
    bindings: BTreeMap<String, toml::Value>,
    #[serde(default)]
    wezterm: RawApp,
    #[serde(default, rename = "doubleCommander")]
    double_commander: RawApp,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawApp {
    #[serde(default)]
    exe: PathBuf,
    command: Option<PathBuf>,
    #[serde(default)]
    args: Vec<String>,
}

impl RawApp {
    fn parse(self) -> Result<AppConfig> {
        if self.exe.as_os_str().is_empty() && self.command.is_none() && self.args.is_empty() {
            return Ok(AppConfig {
                exe: PathBuf::new(),
                command: PathBuf::new(),
                args: Vec::new(),
            });
        }
        let exe = kit::config::expand_app_path(&self.exe);
        let command = kit::config::expand_app_path(self.command.as_ref().unwrap_or(&exe));
        for path in [&exe, &command] {
            if !path.is_absolute() && !kit::config::is_executable_name(path) {
                bail!("app exe and command must be absolute paths or executable file names");
            }
        }
        Ok(AppConfig {
            exe,
            command,
            args: self.args,
        })
    }
}

pub fn parse(text: &str) -> Result<Config> {
    let file: FileConfig = toml::from_str(text)?;
    let mut bindings = Vec::new();
    for (combo, action) in file.bindings {
        if action.as_bool() == Some(false) {
            continue;
        }
        let Some(action) = action.as_str() else {
            bail!("app-toggle action for `{combo}` must be a string or false");
        };
        let combo = combo
            .parse::<Combo>()
            .with_context(|| format!("invalid app-toggle combo `{combo}`"))?;
        let action = match action {
            "wezterm" => AppKind::WezTerm,
            "doubleCommander" => AppKind::DoubleCommander,
            _ => bail!("unknown app-toggle action `{action}`"),
        };
        bindings.push(Binding { combo, action });
    }
    Ok(Config {
        bindings,
        wezterm: file.wezterm.parse().context("invalid [wezterm]")?,
        double_commander: file
            .double_commander
            .parse()
            .context("invalid [doubleCommander]")?,
    })
}

fn quoted(text: impl Into<String>) -> String {
    toml::Value::String(text.into()).to_string()
}

fn render_app(name: &str, app: &AppConfig) -> String {
    if app.exe.as_os_str().is_empty() && app.command.as_os_str().is_empty() {
        return String::new();
    }
    let args = toml::Value::Array(app.args.iter().cloned().map(toml::Value::String).collect());
    format!(
        "[{name}]\nexe = {}\ncommand = {}\nargs = {args}\n",
        quoted(app.exe.to_string_lossy()),
        quoted(app.command.to_string_lossy()),
    )
}

pub fn render(config: &Config) -> String {
    let mut bindings = String::from("[bindings]\n");
    for binding in &config.bindings {
        let action = match binding.action {
            AppKind::WezTerm => "wezterm",
            AppKind::DoubleCommander => "doubleCommander",
        };
        bindings.push_str(&format!(
            "{} = {}\n",
            quoted(binding.combo.to_string()),
            quoted(action)
        ));
    }
    format!(
        "# Focus or launch applications. `exe` is an install path or image name.\n{}\n{}\n{}",
        bindings,
        render_app("wezterm", &config.wezterm),
        render_app("doubleCommander", &config.double_commander),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_leave_personal_apps_and_bindings_disabled() {
        let cfg = Config::default();
        assert!(cfg.bindings.is_empty());
        assert!(cfg.wezterm.exe.as_os_str().is_empty());
        assert!(cfg.wezterm.command.as_os_str().is_empty());
        assert!(cfg.double_commander.exe.as_os_str().is_empty());
        assert!(cfg.double_commander.command.as_os_str().is_empty());
        assert!(parse(&render(&cfg)).unwrap().bindings.is_empty());
        assert!(!DEFAULT_CONFIG.contains("${env:SCOOP}"));
    }

    #[test]
    fn custom_apps_round_trip() {
        let cfg = parse(
            "[bindings]\n'ctrl+f9'='wezterm'\n'ctrl+f10'='doubleCommander'\n\
             [wezterm]\nexe='C:\\One\\one.exe'\nargs=['--new']\n\
             [doubleCommander]\nexe='C:\\Two\\two.exe'\n",
        )
        .unwrap();
        assert_eq!(cfg.wezterm.command, PathBuf::from("C:\\One\\one.exe"));
        let again = parse(&render(&cfg)).unwrap();
        assert_eq!(again.bindings.len(), 2);
        assert_eq!(again.wezterm.args, ["--new"]);
        assert_eq!(again.double_commander.exe, cfg.double_commander.exe);
    }

    #[test]
    fn missing_target_and_launcher_are_reported_before_binding() {
        let missing = std::env::temp_dir().join(format!(
            "desktop-tools-missing-app-toggle-{}",
            std::process::id()
        ));
        let existing = std::env::current_exe().unwrap();
        let mut app = AppConfig {
            exe: missing.clone(),
            command: missing.clone(),
            args: Vec::new(),
        };
        assert_eq!(app.missing_executable(), Some(missing.as_path()));
        app.exe = existing.clone();
        assert_eq!(app.missing_executable(), Some(missing.as_path()));
        app.command = existing;
        assert_eq!(app.missing_executable(), None);
        app.exe = PathBuf::from("installed-anywhere.exe");
        assert_eq!(app.missing_executable(), None);
    }

    #[test]
    fn rejects_relative_paths_and_unknown_actions() {
        assert!(parse(
            "[wezterm]\nexe='apps\\one.exe'\n[doubleCommander]\nexe='C:\\Two\\two.exe'\n"
        )
        .is_err());
        assert!(parse(
            "[bindings]\n'ctrl+f9'='other'\n\
             [wezterm]\nexe='C:\\One\\one.exe'\n\
             [doubleCommander]\nexe='C:\\Two\\two.exe'\n"
        )
        .is_err());
    }
}
