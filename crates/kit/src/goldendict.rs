//! GoldenDict process launching.

use std::io;
use std::process::Command;

pub struct GoldenDict;

impl Default for GoldenDict {
    fn default() -> Self {
        Self::new()
    }
}

impl GoldenDict {
    pub const fn new() -> Self {
        Self
    }

    pub fn query(&self, executable: &str, args: &[String]) -> io::Result<()> {
        Command::new(executable).args(args).spawn()?;
        Ok(())
    }
}

/// GoldenDict 1.5.x queries the main window on cold start even for popup-group
/// requests, and routes warm-start words itself. Set both groups so whichever
/// window handles the query uses the requested group.
pub fn search_args(group: &str, popup: bool, query: &str) -> Vec<String> {
    let mut args = Vec::with_capacity(4);
    if !group.is_empty() {
        args.push(format!("--group-name={group}"));
        args.push(format!("--popup-group-name={group}"));
    }
    if popup {
        args.push("--scanpopup".into());
    }
    args.push(query.to_string());
    args
}

#[cfg(test)]
mod tests {
    use super::search_args;

    #[test]
    fn group_and_popup_flags_cover_cold_and_warm_windows() {
        assert_eq!(search_args("", false, "word"), vec!["word"]);
        assert_eq!(search_args("", true, "word"), vec!["--scanpopup", "word"]);
        assert_eq!(
            search_args("user chosen group", false, "word"),
            vec![
                "--group-name=user chosen group",
                "--popup-group-name=user chosen group",
                "word"
            ]
        );
        assert_eq!(
            search_args("我的 组", true, "word"),
            vec![
                "--group-name=我的 组",
                "--popup-group-name=我的 组",
                "--scanpopup",
                "word"
            ]
        );
    }
}
