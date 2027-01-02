//! Shared scaffolding for the keytools-rs apps, ported from keymap-rs.
//!
//! - [`keys`]: key/combo parsing (`ctrl+shift+c`, `win+f2`) shared by config files
//! - [`config`]: TOML config created next to the exe on first run
//! - [`icon`]: shared executable/tray identities, states and multi-size ICO encoding
//! - Windows only (phase 1): [`tray`], [`hotkey`], [`win`]
//! - Linux: stubs with an adaptation checklist (see MERGE.md deferred boundaries)

pub mod config;
pub mod hotkey_sequence;
pub mod icon;
pub mod ipc;
pub mod keys;
pub mod layout;
pub mod menu;

#[cfg(windows)]
pub mod goldendict;
#[cfg(windows)]
pub mod hotkey;
#[cfg(windows)]
pub mod lowkey;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod win;

#[cfg(target_os = "linux")]
pub mod linux;

/// What to do when a platform feature is not implemented yet.
#[cfg(target_os = "linux")]
pub fn unimplemented(feature: &str) -> ! {
    linux::stub(feature)
}
