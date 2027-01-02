//! Explorer taskbar primitives shared by the native taskbar features.

#[cfg(windows)]
pub mod config;
#[cfg(windows)]
pub mod message;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod win;
