//! One hotkey that ensures a configured application set is running and placed.

pub mod config;
mod state;

pub use config::{Config as StartUpConfig, StartUpAction, StartUpApp, DEFAULT_CONFIG};
pub use state::{Event as StartUpEvent, Platform as StartUpPlatform, StartUp};
