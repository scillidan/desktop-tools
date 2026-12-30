use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use window_app_toggle::config::AppConfig;
use window_core::{Binding, Combo, DesktopTarget};
use window_rectangle::RectangleAction;

pub const DEFAULT_CONFIG: &str = include_str!("../window-start-up.toml");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartUpAction {
    StartUp,
}

impl StartUpAction {
    pub fn as_str(self) -> &'static str {
        "startUp"
    }
}

#[derive(Clone, Debug)]
pub struct StartUpApp {
    pub app: AppConfig,
    pub place: Option<RectangleAction>,
    pub desktop: Option<DesktopTarget>,
}

#[derive(Clone)]
pub struct Config {
    pub bindings: Vec<Binding<StartUpAction>>,
    pub apps: BTreeMap<String, StartUpApp>,
}

impl Default for Config {
    fn default() -> Self {
        parse(DEFAULT_CONFIG).expect("default Start Up config")
    }
}

fn parse_desktop(value: &toml::Value) -> Result<DesktopTarget> {
    DesktopTarget::from_config(value)
}

fn parse_apps(value: Option<&toml::Value>) -> Result<BTreeMap<String, StartUpApp>> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_table()
        .context("[apps] must contain named application tables")?;
    let mut apps = BTreeMap::new();
    for (name, value) in table {
        if value.as_bool() == Some(false) {
            continue;
        }
        let raw = value
            .as_table()
            .with_context(|| format!("[apps.{name}] must be a table"))?;
        for key in raw.keys() {
            if !matches!(
                key.as_str(),
                "exe" | "command" | "args" | "place" | "desktop"
            ) {
                anyhow::bail!("unknown key `{key}` in [apps.{name}]");
            }
        }
        let path = |key| -> Result<PathBuf> {
            let value = raw
                .get(key)
                .and_then(toml::Value::as_str)
                .with_context(|| format!("[apps.{name}].{key} must be a path string"))?;
            let path = kit::config::expand_app_path(Path::new(value));
            anyhow::ensure!(
                path.is_absolute() || kit::config::is_executable_name(&path),
                "[apps.{name}].{key} must be absolute or an executable file name"
            );
            Ok(path)
        };
        let exe = path("exe")?;
        let command = if raw.contains_key("command") {
            path("command")?
        } else {
            exe.clone()
        };
        let args = raw
            .get("args")
            .map(|value| {
                value
                    .as_array()
                    .context("args must be an array of strings")?
                    .iter()
                    .map(|arg| {
                        arg.as_str()
                            .map(str::to_string)
                            .context("args must be an array of strings")
                    })
                    .collect()
            })
            .transpose()?
            .unwrap_or_default();
        let place = raw
            .get("place")
            .map(|value| {
                let preset = value
                    .as_str()
                    .context("place must be a Rectangle preset name")?;
                let action = RectangleAction::parse(preset)
                    .with_context(|| format!("unknown Rectangle preset `{preset}`"))?;
                anyhow::ensure!(
                    action != RectangleAction::SwapWindows,
                    "swapWindows is not a placement preset"
                );
                Ok(action)
            })
            .transpose()
            .with_context(|| format!("invalid [apps.{name}].place"))?;
        let desktop = raw
            .get("desktop")
            .map(parse_desktop)
            .transpose()
            .with_context(|| format!("invalid [apps.{name}].desktop"))?;
        apps.insert(
            name.clone(),
            StartUpApp {
                app: AppConfig { exe, command, args },
                place,
                desktop,
            },
        );
    }
    Ok(apps)
}

pub fn parse(text: &str) -> Result<Config> {
    let value: toml::Value = toml::from_str(text)?;
    let root = value
        .as_table()
        .context("Start Up config root must be a table")?;
    for key in root.keys() {
        if !matches!(key.as_str(), "bindings" | "apps") {
            anyhow::bail!("unknown Start Up config key `{key}`");
        }
    }
    let mut bindings = Vec::new();
    if let Some(value) = root.get("bindings") {
        for (combo, action) in value.as_table().context("[bindings] must be a table")? {
            if action.as_bool() == Some(false) || action.as_str() == Some("none") {
                continue;
            }
            anyhow::ensure!(
                action.as_str() == Some("startUp"),
                "Start Up binding `{combo}` must be `startUp` or false"
            );
            bindings.push(Binding {
                combo: combo
                    .parse::<Combo>()
                    .with_context(|| format!("invalid Start Up combo `{combo}`"))?,
                action: StartUpAction::StartUp,
            });
        }
    }
    bindings.sort_by_key(|binding| binding.combo);
    Ok(Config {
        bindings,
        apps: parse_apps(root.get("apps"))?,
    })
}

fn quoted(text: impl Into<String>) -> String {
    toml::Value::String(text.into()).to_string()
}

/// Used only when materializing a legacy configuration; normal user files stay
/// sparse and are never rewritten by the daemon.
pub fn render(config: &Config) -> String {
    let mut text = String::from("[bindings]\n");
    for binding in &config.bindings {
        text.push_str(&format!(
            "{} = \"startUp\"\n",
            quoted(binding.combo.to_string())
        ));
    }
    for (name, app) in &config.apps {
        text.push_str(&format!("\n[apps.{name}]\n"));
        text.push_str(&format!(
            "exe = {}\n",
            quoted(app.app.exe.to_string_lossy())
        ));
        text.push_str(&format!(
            "command = {}\n",
            quoted(app.app.command.to_string_lossy())
        ));
        let args = toml::Value::Array(
            app.app
                .args
                .iter()
                .cloned()
                .map(toml::Value::String)
                .collect(),
        );
        text.push_str(&format!("args = {args}\n"));
        if let Some(place) = app.place {
            text.push_str(&format!("place = \"{}\"\n", place.as_str()));
        }
        if let Some(desktop) = app.desktop {
            match desktop {
                DesktopTarget::Current => text.push_str("desktop = \"current\"\n"),
                DesktopTarget::Number(n) => text.push_str(&format!("desktop = {n}\n")),
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_only_the_approved_hotkey_and_no_apps() {
        let cfg = Config::default();
        assert_eq!(cfg.bindings.len(), 1);
        assert_eq!(cfg.bindings[0].combo.to_string(), "ctrl+alt+win+f11");
        assert!(cfg.apps.is_empty());
    }

    #[test]
    fn parses_apps_and_preserves_argument_boundaries() {
        let cfg = parse(
            r#"
[bindings]
"ctrl+alt+win+f11" = "startUp"
[apps.editor]
exe = 'C:\Tools\editor.exe'
args = ["--new-window", "path with spaces"]
place = "moveToRight"
desktop = "current"
"#,
        )
        .unwrap();
        let app = &cfg.apps["editor"];
        assert_eq!(app.app.args, ["--new-window", "path with spaces"]);
        assert_eq!(app.app.command, app.app.exe);
        assert_eq!(app.place, Some(RectangleAction::MoveToRight));
        assert_eq!(app.desktop, Some(DesktopTarget::Current));
        let rendered = render(&cfg);
        assert_eq!(
            parse(&rendered).unwrap().apps["editor"].app.args,
            app.app.args
        );
    }

    #[test]
    fn accepts_path_executables_and_rejects_relative_paths_and_bad_desktops() {
        let cfg = parse("[apps.good]\nexe = 'editor.exe'\ncommand = 'editor.exe'").unwrap();
        assert_eq!(cfg.apps["good"].app.exe, PathBuf::from("editor.exe"));
        assert!(parse("[apps.bad]\nexe = 'apps\\editor.exe'").is_err());
        assert!(parse("[apps.bad]\nexe = 'C:\\bad.exe'\ndesktop = 0").is_err());
        assert!(parse("[apps.bad]\nexe = 'C:\\bad.exe'\nunknown = true").is_err());
    }
}
