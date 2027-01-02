//! Shared UI Automation mutex for Explorer taskbar queries.

use std::sync::{Mutex, MutexGuard};

// Explorer's legacy UIA provider can block when modules query it concurrently.
static UIA_LOCK: Mutex<()> = Mutex::new(());

pub fn lock_ui() -> MutexGuard<'static, ()> {
    UIA_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
