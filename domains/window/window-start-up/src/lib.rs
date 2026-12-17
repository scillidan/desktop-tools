//! One hotkey that safely starts or restarts a configured application set.

pub mod config;
mod state;

pub use config::{Config as StartUpConfig, StartUpAction, StartUpApp, DEFAULT_CONFIG};
pub use state::{Event as StartUpEvent, Platform as StartUpPlatform, StartUp};
