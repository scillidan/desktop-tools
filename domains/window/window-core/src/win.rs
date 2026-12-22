//! Small Win32 window primitives shared by window feature modules.

use crate::{Rect, WinId};
use anyhow::Result;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, GA_ROOT, GWL_EXSTYLE,
    WS_EX_TOOLWINDOW,
};

pub fn hwnd_of(id: WinId) -> HWND {
    HWND(id as *mut core::ffi::c_void)
}

pub fn id_of(hwnd: HWND) -> WinId {
    hwnd.0 as usize as u64
}

/// Focus the first usable window created by `pid`, without blocking the caller.
pub fn focus_process_window_async(pid: u32, timeout: Duration) {
    std::thread::spawn(move || {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(hwnd) = process_window(pid) {
                let _ = focus_window(hwnd);
                return;
            }
            if Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
}

fn process_window(pid: u32) -> Option<HWND> {
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let (pid, found) = unsafe { &mut *(lparam.0 as *mut (u32, Option<HWND>)) };
        let mut window_pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
        if window_pid == *pid && zonable(hwnd) {
            *found = Some(hwnd);
            BOOL(0)
        } else {
            BOOL(1)
        }
    }

    let mut found = (pid, None);
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut found as *mut _ as isize));
    }
    found.1
}

trait FocusApi {
    fn current_thread(&mut self) -> u32;
    fn foreground_thread(&mut self) -> u32;
    fn target_thread(&mut self, hwnd: HWND) -> u32;
    fn attach(&mut self, from: u32, to: u32, attach: bool) -> bool;
    fn set_foreground(&mut self, hwnd: HWND) -> bool;
    fn set_focus(&mut self, hwnd: HWND);
}

struct Win32Focus;

impl FocusApi for Win32Focus {
    fn current_thread(&mut self) -> u32 {
        unsafe { GetCurrentThreadId() }
    }

    fn foreground_thread(&mut self) -> u32 {
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), None) }
    }

    fn target_thread(&mut self, hwnd: HWND) -> u32 {
        unsafe { GetWindowThreadProcessId(hwnd, None) }
    }

    fn attach(&mut self, from: u32, to: u32, attach: bool) -> bool {
        unsafe { AttachThreadInput(from, to, attach).as_bool() }
    }

    fn set_foreground(&mut self, hwnd: HWND) -> bool {
        unsafe { SetForegroundWindow(hwnd).as_bool() }
    }

    fn set_focus(&mut self, hwnd: HWND) {
        unsafe {
            let _ = SetFocus(Some(hwnd));
        }
    }
}

/// Bring `hwnd` to the foreground and give its input queue keyboard focus.
pub fn focus_window(hwnd: HWND) -> Result<()> {
    focus_with(&mut Win32Focus, hwnd)
}

fn focus_with(api: &mut impl FocusApi, hwnd: HWND) -> Result<()> {
    let this = api.current_thread();
    let foreground = api.foreground_thread();
    let target = api.target_thread(hwnd);
    let mut foreground_attached = false;
    let mut target_attached = false;
    let result = (|| {
        anyhow::ensure!(target != 0, "target window has no input thread");
        if foreground != 0 && foreground != this && foreground != target {
            foreground_attached = api.attach(this, foreground, true);
            anyhow::ensure!(
                foreground_attached,
                "AttachThreadInput to the foreground thread was refused"
            );
        }
        if target != this {
            target_attached = api.attach(this, target, true);
            anyhow::ensure!(
                target_attached,
                "AttachThreadInput to the target thread was refused"
            );
        }
        let ok = api.set_foreground(hwnd);
        if ok {
            api.set_focus(hwnd);
        }
        anyhow::ensure!(ok, "SetForegroundWindow was refused");
        Ok(())
    })();
    if target_attached {
        let _ = api.attach(this, target, false);
    }
    if foreground_attached {
        let _ = api.attach(this, foreground, false);
    }
    result
}

/// Relaxed window eligibility shared by switcher, rectangle and drag gestures.
pub fn zonable(hwnd: HWND) -> bool {
    eligible(hwnd, false)
}

/// App toggle must still find its minimized window so it can restore it rather
/// than launch another process.
pub fn restorable(hwnd: HWND) -> bool {
    eligible(hwnd, true)
}

fn eligible(hwnd: HWND, include_minimized: bool) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        if GetAncestor(hwnd, GA_ROOT) != hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || (!include_minimized && IsIconic(hwnd).as_bool())
        {
            return false;
        }
        let mut buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut buf);
        if n == 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&buf[..n as usize]);
        if matches!(
            class.as_str(),
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Progman"
                | "WorkerW"
                | "SysListView32"
                | "ForegroundStaging"
        ) {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        ex & WS_EX_TOOLWINDOW.0 as i32 == 0
    }
}

pub fn rect_of(r: RECT) -> Rect {
    Rect {
        l: r.left,
        t: r.top,
        r: r.right,
        b: r.bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockFocus {
        current: u32,
        foreground: u32,
        target: u32,
        fail_attach: Option<u32>,
        foreground_ok: bool,
        events: Vec<String>,
    }

    impl MockFocus {
        fn new(current: u32, foreground: u32, target: u32) -> Self {
            Self {
                current,
                foreground,
                target,
                fail_attach: None,
                foreground_ok: true,
                events: Vec::new(),
            }
        }
    }

    impl FocusApi for MockFocus {
        fn current_thread(&mut self) -> u32 {
            self.current
        }

        fn foreground_thread(&mut self) -> u32 {
            self.foreground
        }

        fn target_thread(&mut self, _hwnd: HWND) -> u32 {
            self.target
        }

        fn attach(&mut self, from: u32, to: u32, attach: bool) -> bool {
            self.events.push(format!("attach:{from}:{to}:{attach}"));
            self.fail_attach != Some(to)
        }

        fn set_foreground(&mut self, hwnd: HWND) -> bool {
            self.events.push(format!("foreground:{}", id_of(hwnd)));
            self.foreground_ok
        }

        fn set_focus(&mut self, hwnd: HWND) {
            self.events.push(format!("focus:{}", id_of(hwnd)));
        }
    }

    #[test]
    fn focus_attaches_target_and_detaches_in_reverse_order() {
        let mut mock = MockFocus::new(1, 2, 3);
        focus_with(&mut mock, hwnd_of(10)).unwrap();
        assert_eq!(
            mock.events,
            [
                "attach:1:2:true",
                "attach:1:3:true",
                "foreground:10",
                "focus:10",
                "attach:1:3:false",
                "attach:1:2:false",
            ]
        );
    }

    #[test]
    fn focus_sets_keyboard_focus_without_cross_thread_attachments() {
        let mut mock = MockFocus::new(3, 3, 3);
        focus_with(&mut mock, hwnd_of(10)).unwrap();
        assert_eq!(mock.events, ["foreground:10", "focus:10"]);
    }

    #[test]
    fn failed_target_attachment_still_detaches_foreground() {
        let mut mock = MockFocus::new(1, 2, 3);
        mock.fail_attach = Some(3);
        assert!(focus_with(&mut mock, hwnd_of(10)).is_err());
        assert_eq!(
            mock.events,
            ["attach:1:2:true", "attach:1:3:true", "attach:1:2:false",]
        );
    }

    #[test]
    fn refused_foreground_change_detaches_both_threads() {
        let mut mock = MockFocus::new(1, 2, 3);
        mock.foreground_ok = false;
        assert!(focus_with(&mut mock, hwnd_of(10)).is_err());
        assert_eq!(
            mock.events,
            [
                "attach:1:2:true",
                "attach:1:3:true",
                "foreground:10",
                "attach:1:3:false",
                "attach:1:2:false",
            ]
        );
    }
}
