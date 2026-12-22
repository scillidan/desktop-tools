//! Win32 helpers shared by all apps: single instance, HKCU Run autostart,
//! message boxes, opening folders. Ported from keymap-rs `platform/windows.rs`.

use anyhow::{Context, Result};
use std::path::Path;
use windows::Win32::Foundation::HANDLE;

pub const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Named mutex; a second instance exits while this guard is alive.
pub struct SingleInstanceGuard {
    _handle: HANDLE,
}

/// Bail if another instance is already running. The app decides how to report
/// the error (a standalone dialog or hosted stderr).
/// Join the calling thread to its COM apartment; an existing MTA is accepted.
/// Initialize a COM STA without replacing an existing apartment choice.
///
/// # Safety
/// The caller must keep the thread's COM apartment alive while interfaces
/// created on that thread are in use.
pub unsafe fn com_init() -> Result<()> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() && hr != RPC_E_CHANGED_MODE {
        anyhow::bail!("CoInitializeEx failed: {hr:?}");
    }
    Ok(())
}

pub fn ensure_single_instance(name: &str) -> Result<SingleInstanceGuard> {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    if let Some(pid) = wait_pid_arg(std::env::args().skip(1)) {
        wait_for_process(pid, 5000);
    }

    let mutex_name = windows::core::HSTRING::from(format!("Local\\keytools-rs-{name}"));
    // Reload may come from an older binary that does not pass --wait-pid, so
    // also wait for the old process to release the mutex. A deliberate second
    // launch gets the same 5 s grace, then the usual message.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let handle = unsafe { CreateMutexW(None, true, &mutex_name)? };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return Ok(SingleInstanceGuard { _handle: handle });
        }
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        if std::time::Instant::now() >= deadline {
            anyhow::bail!("{name} is already running");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// `--wait-pid <pid>` / `--wait-pid=<pid>`; used by Reload so the replacement
/// process does not race the old one's single-instance mutex.
fn wait_pid_arg(mut args: impl Iterator<Item = String>) -> Option<u32> {
    while let Some(arg) = args.next() {
        if arg == "--wait-pid" {
            return args.next().and_then(|s| s.parse().ok());
        }
        if let Some(value) = arg.strip_prefix("--wait-pid=") {
            return value.parse().ok();
        }
    }
    None
}

fn wait_for_process(pid: u32, timeout_ms: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        unsafe {
            let _ = WaitForSingleObject(handle, timeout_ms);
            let _ = CloseHandle(handle);
        }
    }
}

/// Launch a user-owned application outside the plugin's kill-on-close job.
pub fn spawn_external(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;

    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn()
}

/// Is `value_name` registered in HKCU Run?
pub fn autostart_enabled(value_name: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let subkey = HSTRING::from(RUN_KEY_PATH);
    let value = HSTRING::from(value_name);
    let mut len: u32 = 0;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey,
            &value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut len),
        )
    };
    r.is_ok() && len > 0
}

/// Register/remove the current exe in HKCU Run under `value_name`.
pub fn set_autostart(value_name: &str, on: bool) -> Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };
    let subkey = HSTRING::from(RUN_KEY_PATH);
    let value = HSTRING::from(value_name);
    let mut key = windows::Win32::System::Registry::HKEY::default();
    unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, &subkey, Some(0), KEY_SET_VALUE, &mut key).ok()?;
        if on {
            let exe = std::env::current_exe()?.to_string_lossy().into_owned();
            let wide: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
            RegSetValueExW(
                key,
                &value,
                Some(0),
                REG_SZ,
                Some(std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * 2,
                )),
            )
            .ok()?;
        } else {
            let _ = RegDeleteValueW(key, &value);
        }
        let _ = RegCloseKey(key);
    }
    Ok(())
}

/// Show a modal error dialog.
pub fn message_box(title: &str, text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title = HSTRING::from(title);
    let text = HSTRING::from(text);
    unsafe {
        MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR);
    }
}

pub fn hosted() -> bool {
    std::env::args().any(|arg| arg == "--plugin")
}

/// Hosted plugins report fatal errors through captured stderr; only standalone
/// mode may block a user session with a modal dialog.
pub fn fatal_error(title: &str, text: &str) -> ! {
    if hosted() {
        eprintln!("{title}: {text}");
    } else {
        message_box(title, text);
    }
    std::process::exit(1)
}

/// Show a modal informational dialog (no error icon).
pub fn info_box(title: &str, text: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let title = HSTRING::from(title);
    let text = HSTRING::from(text);
    unsafe {
        MessageBoxW(None, &text, &title, MB_OK | MB_ICONINFORMATION);
    }
}

/// Yes/No question; true when the user picked Yes.
pub fn message_box_yesno(title: &str, text: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let title = HSTRING::from(title);
    let text = HSTRING::from(text);
    unsafe { MessageBoxW(None, &text, &title, MB_YESNO | MB_ICONQUESTION) == IDYES }
}

/// Open a folder in Explorer.
pub fn open_folder(path: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

/// Open a file or URL with its default handler.
pub fn open_with_default(path: &Path) {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(path.to_string_lossy().as_ref());
    unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            &file,
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// Open a profile file with its same-name default reference when available.
pub fn edit_config(path: &Path) {
    if let Err(error) = edit_profile_config(path) {
        eprintln!("cannot edit {}: {error:#}", path.display());
    }
}

pub fn edit_profile_config(path: &Path) -> Result<()> {
    let default = path.parent().and_then(|parent| {
        path.file_name()
            .map(|name| parent.join("defaults").join(name))
    });
    match default {
        Some(default) if default.exists() => edit_config_pair(&default, path),
        _ => edit_configs(&[path]),
    }
}

/// Open the generated default and its user override in one editor invocation.
pub fn edit_config_pair(default: &Path, user: &Path) -> Result<()> {
    edit_configs(&[default, user])
}

pub fn edit_configs(paths: &[&Path]) -> Result<()> {
    anyhow::ensure!(!paths.is_empty(), "no config files supplied");
    let editor = crate::config::editor();
    editor_command(&editor, paths)
        .spawn()
        .with_context(|| format!("cannot launch editor `{editor}`"))?;
    Ok(())
}

/// `cmd /S /C` resolves `.cmd` editor shims and preserves quoted paths. The
/// extra outer quotes stop `/S` from removing quotes around spaced file names.
fn editor_command(editor: &str, paths: &[&Path]) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let editor = crate::config::expand_env(editor);
    let files = paths
        .iter()
        .map(|path| format!("\"{}\"", path.display()))
        .collect::<Vec<_>>()
        .join(" ");
    let mut cmd = std::process::Command::new("cmd");
    cmd.args(["/S", "/C"])
        .raw_arg(format!("\"{editor} {files}\""))
        .creation_flags(CREATE_NO_WINDOW.0);
    cmd
}

/// Run a command line with ShellExecute (like AHK `Run`).
pub fn run_command(cmd: &str) {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(cmd);
    unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            &file,
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::editor_command;

    #[test]
    fn editor_command_passes_default_and_user_as_two_arguments() {
        let root = std::env::var_os("TEMP")
            .map(std::path::PathBuf::from)
            .expect("TEMP is required for the editor expansion test");
        let dir = root.join(format!("kit editor {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("args.txt");
        let script = dir.join("fake editor.cmd");
        std::fs::write(&script, format!("@echo %* > \"{}\"\r\n", log.display())).unwrap();
        let default = dir.join("default config.toml");
        let user = dir.join("user config.toml");
        std::fs::write(&default, "").unwrap();
        std::fs::write(&user, "").unwrap();

        let editor = format!(
            "\"${{env:TEMP}}\\kit editor {}\\fake editor.cmd\"",
            std::process::id()
        );
        let mut child = editor_command(&editor, &[&default, &user]).spawn().unwrap();
        child.wait().unwrap();

        let logged = std::fs::read_to_string(&log).unwrap();
        let default_pos = logged.find(&default.display().to_string()).unwrap();
        let user_pos = logged.find(&user.display().to_string()).unwrap();
        assert!(default_pos < user_pos, "{logged}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ------------------------------------------------------- window / process

use windows::Win32::Foundation::HWND;

/// The foreground window, if any.
pub fn foreground_hwnd() -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.0.is_null()).then_some(hwnd)
}

/// The window under the cursor (`WindowFromPoint`, like AHK `MouseGetPos`).
pub fn hwnd_under_cursor() -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, WindowFromPoint};
    let mut pt = windows::Win32::Foundation::POINT::default();
    let got = unsafe { GetCursorPos(&mut pt) };
    if got.is_err() {
        return None;
    }
    let hwnd = unsafe { WindowFromPoint(pt) };
    (!hwnd.0.is_null()).then_some(hwnd)
}

/// Process file name (e.g. `notepad.exe`) of the window's owner, lowercased.
pub fn process_name(hwnd: HWND) -> Option<String> {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
}

#[derive(Clone, Copy)]
struct ForegroundAppFacts<'a> {
    visible: bool,
    minimized: bool,
    cloaked: bool,
    own_process: bool,
    class_name: &'a str,
    process_name: Option<&'a str>,
    ex_style: u32,
}

fn class_is(class_name: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| class_name.eq_ignore_ascii_case(candidate))
}

fn eligible_foreground_app(facts: ForegroundAppFacts<'_>) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    };

    const EXCLUDED_CLASSES: &[&str] = &[
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "Progman",
        "WorkerW",
        "ForegroundStaging",
        "TaskSwitcherWnd",
        "MultitaskingViewFrame",
        "TaskListThumbnailWnd",
        "NotifyIconOverflowWindow",
        "TopLevelWindowForOverflowXaml",
        "#32768",
        "tooltips_class32",
    ];
    const CORE_WINDOW_SHELL_PROCESSES: &[&str] = &[
        "explorer.exe",
        "shellexperiencehost.exe",
        "startmenuexperiencehost.exe",
        "searchhost.exe",
        "searchapp.exe",
        "searchui.exe",
        "shellhost.exe",
    ];

    if !facts.visible || facts.minimized || facts.cloaked || facts.own_process {
        return false;
    }
    if class_is(facts.class_name, EXCLUDED_CLASSES) {
        return false;
    }
    if facts
        .class_name
        .eq_ignore_ascii_case("Windows.UI.Core.CoreWindow")
        && facts
            .process_name
            .is_some_and(|name| class_is(name, CORE_WINDOW_SHELL_PROCESSES))
    {
        return false;
    }
    facts.ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP).0 == 0
}

/// The real foreground application window, excluding shell and transient UI.
/// Never falls back to the window under the mouse cursor.
pub fn foreground_app_hwnd() -> Option<HWND> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetClassNameW, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, GA_ROOTOWNER, GWL_EXSTYLE,
    };

    let hwnd = unsafe { GetAncestor(foreground_hwnd()?, GA_ROOTOWNER) };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let mut class_buf = [0u16; 256];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) } as usize;
    let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
    let process_name = class_name
        .eq_ignore_ascii_case("Windows.UI.Core.CoreWindow")
        .then(|| process_name(hwnd))
        .flatten();
    let mut cloaked = 0u32;
    let cloaked = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    };
    let facts = ForegroundAppFacts {
        visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
        minimized: unsafe { IsIconic(hwnd) }.as_bool(),
        cloaked,
        own_process: pid == std::process::id(),
        class_name: &class_name,
        process_name: process_name.as_deref(),
        ex_style: unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32,
    };
    eligible_foreground_app(facts).then_some(hwnd)
}

/// Lowercase process file name of the eligible foreground application window.
pub fn foreground_app_process() -> Option<String> {
    foreground_app_hwnd().and_then(process_name)
}

/// Monotonic clipboard-change counter (`GetClipboardSequenceNumber`). Unlike
/// comparing text, this also detects a copy of the same word, so double-click
/// search works when the selection is already in the clipboard.
pub fn clipboard_sequence() -> u32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    unsafe { GetClipboardSequenceNumber() }
}

// ----------------------------------------------------------------- input

fn key_input(
    vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY,
    flags: windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS,
) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[windows::Win32::UI::Input::KeyboardAndMouse::INPUT]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
    unsafe {
        SendInput(
            inputs,
            std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::INPUT>() as i32,
        );
    }
}

/// Press and release a virtual key (like AHK `Send {Blind}{Esc}`).
pub fn send_key(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
    send(&[
        key_input(vk, KEYBD_EVENT_FLAGS(0)),
        key_input(vk, KEYEVENTF_KEYUP),
    ]);
}

/// Inject Ctrl+C (AHK `Send ^c`).
pub fn send_ctrl_c() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    send(&[
        key_input(VK_LCONTROL, KEYBD_EVENT_FLAGS(0)),
        key_input(VK_C, KEYBD_EVENT_FLAGS(0)),
        key_input(VK_C, KEYEVENTF_KEYUP),
        key_input(VK_LCONTROL, KEYEVENTF_KEYUP),
    ]);
}

// ------------------------------------------------------------------ tips

/// Show `text` in a tracking tooltip centered on the active window (or the
/// screen), for `duration` — the AHK `ToolTip` pattern used by several tools.
pub fn center_tip(text: &str, duration: std::time::Duration) {
    let text = text.to_string();
    std::thread::spawn(move || {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::Controls::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOPMOST,
                windows::core::w!("tooltips_class32"),
                None,
                WS_POPUP | WINDOW_STYLE(TTS_NOPREFIX | TTS_ALWAYSTIP),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                None,
                None,
            ) else {
                return;
            };
            let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let ti = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_ABSOLUTE,
                hwnd: HWND(std::ptr::null_mut()),
                uId: 0,
                rect: Default::default(),
                hinst: windows::Win32::Foundation::HINSTANCE(std::ptr::null_mut()),
                lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
                lParam: LPARAM(0),
                lpReserved: std::ptr::null_mut(),
            };
            SendMessageW(
                hwnd,
                TTM_ADDTOOLW,
                None,
                Some(LPARAM(&ti as *const _ as isize)),
            );
            let Some((x, y)) = foreground_center() else {
                let _ = DestroyWindow(hwnd);
                return;
            };
            let pos = ((x & 0xffff) | ((y & 0xffff) << 16)) as isize;
            SendMessageW(hwnd, TTM_TRACKPOSITION, None, Some(LPARAM(pos)));
            SendMessageW(
                hwnd,
                TTM_TRACKACTIVATE,
                Some(WPARAM(1)),
                Some(LPARAM(&ti as *const _ as isize)),
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            std::thread::sleep(duration);
            let _ = DestroyWindow(hwnd);
        }
    });

    /// Center point of the foreground window, or the screen.
    #[cfg(windows)]
    fn foreground_center() -> Option<(i32, i32)> {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, GetWindowRect, SM_CXSCREEN, SM_CYSCREEN,
        };
        unsafe {
            if let Some(hwnd) = foreground_hwnd() {
                let mut rc = windows::Win32::Foundation::RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    return Some(((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2));
                }
            }
            Some((
                GetSystemMetrics(SM_CXSCREEN) / 2,
                GetSystemMetrics(SM_CYSCREEN) / 2,
            ))
        }
    }
}

// ------------------------------------------------------- keyboard layout

/// Display name of a keyboard layout: `HKLM\...\Keyboard Layouts\<klid>`
/// value `Layout Text` (e.g. klid 0x409 -> "US"). None if not found.
pub fn layout_text(klid_loword: u32) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let subkey = HSTRING::from(format!(
        r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{klid_loword:08X}"
    ));
    let value = HSTRING::from("Layout Text");
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &subkey,
            &value,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    r.ok()
        .ok()
        .filter(|_| len >= 2)
        .map(|_| String::from_utf16_lossy(&buf[..(len as usize / 2 - 1)]))
        .filter(|s| !s.is_empty())
}

/// HKL of the keyboard layout attached to the window's input thread.
pub fn layout_of_window(hwnd: HWND) -> Option<isize> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (tid != 0).then(|| unsafe { GetKeyboardLayout(tid).0 as isize })
}

#[cfg(test)]
mod wait_pid_tests {
    use super::wait_pid_arg;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_both_wait_pid_forms() {
        assert_eq!(
            wait_pid_arg(args(&["--profile", "D:/cfg", "--wait-pid", "42"]).into_iter()),
            Some(42)
        );
        assert_eq!(wait_pid_arg(args(&["--wait-pid=7"]).into_iter()), Some(7));
        assert_eq!(wait_pid_arg(args(&["--wait-pid"]).into_iter()), None);
        assert_eq!(wait_pid_arg(args(&["--wait-pid=no"]).into_iter()), None);
        assert_eq!(
            wait_pid_arg(args(&["--profile", "D:/cfg"]).into_iter()),
            None
        );
    }
}

#[cfg(test)]
mod foreground_app_tests {
    use super::{eligible_foreground_app, ForegroundAppFacts};
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    };

    fn facts<'a>(class_name: &'a str, process_name: Option<&'a str>) -> ForegroundAppFacts<'a> {
        ForegroundAppFacts {
            visible: true,
            minimized: false,
            cloaked: false,
            own_process: false,
            class_name,
            process_name,
            ex_style: 0,
        }
    }

    #[test]
    fn ordinary_explorer_and_uwp_app_windows_are_eligible() {
        assert!(eligible_foreground_app(facts(
            "CabinetWClass",
            Some("explorer.exe")
        )));
        assert!(eligible_foreground_app(facts(
            "ApplicationFrameWindow",
            Some("calculator.exe")
        )));
    }

    #[test]
    fn invisible_minimized_cloaked_and_own_windows_are_rejected() {
        let mut window = facts("Notepad", Some("notepad.exe"));
        window.visible = false;
        assert!(!eligible_foreground_app(window));
        window.visible = true;
        window.minimized = true;
        assert!(!eligible_foreground_app(window));
        window.minimized = false;
        window.cloaked = true;
        assert!(!eligible_foreground_app(window));
        window.cloaked = false;
        window.own_process = true;
        assert!(!eligible_foreground_app(window));
    }

    #[test]
    fn shell_and_transient_classes_are_rejected() {
        for class_name in [
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Progman",
            "WorkerW",
            "ForegroundStaging",
            "TaskSwitcherWnd",
            "MultitaskingViewFrame",
            "TaskListThumbnailWnd",
            "NotifyIconOverflowWindow",
            "TopLevelWindowForOverflowXaml",
            "#32768",
            "tooltips_class32",
        ] {
            assert!(
                !eligible_foreground_app(facts(class_name, Some("ordinary.exe"))),
                "accepted {class_name}"
            );
        }
    }

    #[test]
    fn core_window_is_excluded_only_for_shell_processes() {
        for process_name in [
            "explorer.exe",
            "ShellExperienceHost.exe",
            "StartMenuExperienceHost.exe",
            "SearchHost.exe",
            "SearchApp.exe",
            "SearchUI.exe",
            "ShellHost.exe",
        ] {
            assert!(!eligible_foreground_app(facts(
                "Windows.UI.Core.CoreWindow",
                Some(process_name)
            )));
        }
        assert!(eligible_foreground_app(facts(
            "Windows.UI.Core.CoreWindow",
            Some("ordinary-uwp.exe")
        )));
        assert!(eligible_foreground_app(facts(
            "Windows.UI.Core.CoreWindow",
            None
        )));
    }

    #[test]
    fn transient_extended_styles_are_rejected() {
        for style in [
            WS_EX_TOOLWINDOW,
            WS_EX_NOACTIVATE,
            WS_EX_NOREDIRECTIONBITMAP,
        ] {
            let mut window = facts("Notepad", Some("notepad.exe"));
            window.ex_style = style.0;
            assert!(!eligible_foreground_app(window));
        }
    }
}
