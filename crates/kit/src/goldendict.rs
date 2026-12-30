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
