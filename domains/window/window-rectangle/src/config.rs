use crate::RectangleAction;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;
use window_core::{Binding, ConfigPart, DesktopTarget};

pub const DEFAULT_CONFIG: &str = include_str!("../window-rectangle.toml");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectangleSettings {
    pub gap: i32,
}

#[derive(Clone, Debug)]
pub struct AppRule {
    pub exe: PathBuf,
    pub place: Option<RectangleAction>,
    pub desktop: Option<DesktopTarget>,
}

#[derive(Clone)]
pub struct RectangleConfig {
    pub bindings: Vec<Binding<RectangleAction>>,
    pub settings: RectangleSettings,
    pub apps: BTreeMap<String, AppRule>,
}

impl RectangleAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MoveToLeft => "moveToLeft",
            Self::MoveToRight => "moveToRight",
            Self::MoveToTop => "moveToTop",
            Self::MoveToBottom => "moveToBottom",
            Self::MoveToTopLeft => "moveToTopLeft",
            Self::MoveToTopRight => "moveToTopRight",
            Self::MoveToBottomLeft => "moveToBottomLeft",
            Self::MoveToBottomRight => "moveToBottomRight",
            Self::MoveToCenter => "moveToCenter",
            Self::NextDisplay => "nextDisplay",
            Self::PrevDisplay => "prevDisplay",
            Self::SwapWindows => "swapWindows",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "moveToLeft" => Self::MoveToLeft,
            "moveToRight" => Self::MoveToRight,
            "moveToTop" => Self::MoveToTop,
            "moveToBottom" => Self::MoveToBottom,
            "moveToTopLeft" => Self::MoveToTopLeft,
            "moveToTopRight" => Self::MoveToTopRight,
            "moveToBottomLeft" => Self::MoveToBottomLeft,
            "moveToBottomRight" => Self::MoveToBottomRight,
            "moveToCenter" => Self::MoveToCenter,
            "nextDisplay" => Self::NextDisplay,
            "prevDisplay" => Self::PrevDisplay,
            "swapWindows" => Self::SwapWindows,
            _ => return None,
        })
    }
}

fn parse_apps(value: Option<toml::Value>) -> Result<BTreeMap<String, AppRule>> {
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
        let rule = value
            .as_table()
            .with_context(|| format!("[apps.{name}] must be a table"))?;
        for key in rule.keys() {
            if !matches!(key.as_str(), "exe" | "place" | "desktop") {
                anyhow::bail!("unknown key `{key}` in [apps.{name}]");
            }
        }
        let exe = rule
            .get("exe")
            .and_then(toml::Value::as_str)
            .with_context(|| format!("[apps.{name}].exe must be a path string"))?;
        let exe = kit::config::expand_app_path(std::path::Path::new(exe));
        anyhow::ensure!(
            exe.is_absolute() || kit::config::is_executable_name(&exe),
            "[apps.{name}].exe must be absolute or an executable file name"
        );
        let place = rule
            .get("place")
            .map(|value| {
                let name = value
                    .as_str()
                    .context("place must be a Rectangle preset name")?;
                let action = RectangleAction::parse(name)
                    .with_context(|| format!("unknown Rectangle preset `{name}`"))?;
                anyhow::ensure!(
                    action != RectangleAction::SwapWindows,
                    "swapWindows is not a preset"
                );
                Ok(action)
            })
            .transpose()?;
        let desktop = rule
            .get("desktop")
            .map(DesktopTarget::from_config)
            .transpose()
            .with_context(|| format!("invalid [apps.{name}].desktop"))?;
        anyhow::ensure!(
            place.is_some() || desktop.is_some(),
            "[apps.{name}] needs place and/or desktop"
        );
        apps.insert(
            name.clone(),
            AppRule {
                exe,
                place,
                desktop,
            },
        );
    }
    Ok(apps)
}

pub fn parse(text: &str) -> Result<RectangleConfig> {
    let mut value: toml::Value = text.parse().context("module config is not valid TOML")?;
    let apps = value
        .as_table_mut()
        .context("module config root must be a TOML table")?
        .remove("apps");
    let ConfigPart { bindings, settings } = window_core::config::parse(
        &toml::to_string(&value)?,
        RectangleSettings::default(),
        RectangleAction::parse,
        |settings, key, value| {
            if key != "gap" {
                return Ok(false);
            }
            settings.gap = value
                .as_integer()
                .context("gap must be an integer")?
                .clamp(0, 4096) as i32;
            Ok(true)
        },
    )?;
    Ok(RectangleConfig {
        bindings,
        settings,
        apps: parse_apps(apps)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_enables_swap_with_the_approved_binding() {
        let defaults = parse(DEFAULT_CONFIG).unwrap();
        let swap = defaults
            .bindings
            .iter()
            .find(|b| b.action == RectangleAction::SwapWindows)
            .unwrap();
        assert_eq!(swap.combo.to_string(), "ctrl+alt+win+x");
        let custom = parse("\"ctrl+win+alt+x\" = \"swapWindows\"").unwrap();
        assert_eq!(custom.bindings.len(), 1);
        assert_eq!(custom.bindings[0].action, RectangleAction::SwapWindows);
        assert_eq!(
            defaults.apps["sublime"].desktop,
            Some(DesktopTarget::Current)
        );
        assert_eq!(defaults.apps["sublime"].place, None);
        assert_eq!(
            defaults.apps["sublime"].exe,
            PathBuf::from("sublime_text.exe")
        );
        let disabled =
            kit::config::merge_hotkey_toml(DEFAULT_CONFIG, "apps.sublime = false").unwrap();
        assert!(parse(&disabled).unwrap().apps.is_empty());
    }

    #[test]
    fn parses_new_window_rules_without_changing_bindings() {
        let cfg = parse(
            r#"
gap = 7
"win+alt+h" = "moveToLeft"
[apps.editor]
exe = 'C:\Tools\editor.exe'
place = "moveToCenter"
desktop = "current"
[apps.other]
exe = 'C:\Tools\other.exe'
desktop = 2
"#,
        )
        .unwrap();
        assert_eq!(cfg.bindings.len(), 1);
        assert_eq!(cfg.settings.gap, 7);
        assert_eq!(cfg.apps.len(), 2);
        let editor = &cfg.apps["editor"];
        assert_eq!(editor.place, Some(RectangleAction::MoveToCenter));
        assert_eq!(editor.desktop, Some(DesktopTarget::Current));
        assert_eq!(cfg.apps["other"].desktop, Some(DesktopTarget::Number(2)));
    }

    #[test]
    fn rejects_empty_or_stateful_window_rules() {
        assert!(parse("[apps.empty]\nexe = 'C:\\empty.exe'").is_err());
        assert!(parse("[apps.bad]\nexe = 'apps\\bad.exe'\nplace = 'moveToLeft'").is_err());
        assert!(parse("[apps.bad]\nexe = 'C:\\bad.exe'\nplace = 'swapWindows'").is_err());
        assert!(parse("[apps.bad]\nexe = 'C:\\bad.exe'\ndesktop = 10").is_err());
    }
}
