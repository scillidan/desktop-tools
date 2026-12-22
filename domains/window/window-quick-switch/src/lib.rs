//! Put Save/Open dialogs into Explorer's current folder (Windows only).
//!
//! A 250 ms timer watches the foreground window: an Explorer window refreshes
//! the remembered folder, a newly activated native file dialog (`#32770`) is
//! navigated there once through its file name box. Leaving and returning to the
//! dialog permits one new attempt; there is no periodic address-bar refresh.
//! Only the most recently active Explorer window is used, like QuickSwitch's
//! auto mode.

pub mod config;

use anyhow::{bail, Context, Result};
use kit::win::com_init;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_RETURN};
use windows::Win32::UI::Shell::{IShellWindows, IWebBrowser2, PathCreateFromUrlW};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetClassNameW, GetForegroundWindow, GetParent, SendMessageTimeoutW,
    SetForegroundWindow, SMTO_ABORTIFHUNG,
};

const CLSID_SHELL_WINDOWS: GUID = GUID::from_u128(0x9BA05972_F6A8_11CF_A442_00A0C90A8F39);

struct State {
    /// Folder of the most recently active file manager.
    folder: Option<PathBuf>,
    /// Dialog already handled in this activation, as a raw HWND. Leaving the
    /// dialog clears it, so returning permits one new attempt.
    dialog: isize,
}

impl State {
    fn dialog_activation(&mut self, dialog: Option<isize>) -> bool {
        let Some(dialog) = dialog else {
            self.dialog = 0;
            return false;
        };
        if self.dialog == dialog {
            return false;
        }
        self.dialog = dialog;
        true
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    folder: None,
    dialog: 0,
});
static FILLING: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called from the daemon's 250 ms timer. `auto` is the `quickSwitch`
/// setting: the folder is always remembered so the manual `fileDialog` key
/// works, but dialogs are only navigated automatically when it is on.
pub fn tick(auto: bool) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return;
        }
        let class = class_name(fg);
        if let Some(folder) = file_manager_folder(fg, &class) {
            let mut st = state();
            st.dialog_activation(None);
            st.folder = Some(folder);
            return;
        }
        if class != "#32770" || !is_file_dialog(fg) {
            state().dialog_activation(None);
            return;
        }
        if !auto || FILLING.load(Ordering::Acquire) {
            return;
        }

        let folder = {
            let mut st = state();
            if !st.dialog_activation(Some(fg.0 as isize)) {
                return;
            }
            st.folder.clone()
        };
        let Some(folder) = folder else {
            return;
        };
        spawn_fill(fg, folder, fill_dialog);
    }
}

/// Auto-fill must not block the daemon thread: its low-level keyboard/mouse
/// hooks would otherwise stall input for every application on the desktop.
fn spawn_fill<F>(dialog: HWND, folder: PathBuf, fill: F)
where
    F: FnOnce(HWND, &Path) -> Result<()> + Send + 'static,
{
    if FILLING.swap(true, Ordering::AcqRel) {
        return;
    }
    // HWND is !Send only because it wraps a raw pointer; the handle is valid
    // on any thread, so carry its integer value into the worker.
    let raw = dialog.0 as isize;
    std::thread::spawn(move || {
        let dialog = HWND(raw as *mut core::ffi::c_void);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                FILLING.store(false, Ordering::Release);
            }
        }
        let _reset = Reset;
        if let Err(e) = fill(dialog, &folder) {
            eprintln!("warn: dialog folder: {e:#}");
        }
    });
}

/// Manual trigger (`fileDialog`): apply the remembered folder to the dialog in
/// front, even if auto mode already gave up on it.
pub fn fill_foreground() -> Result<()> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !is_file_dialog(fg) {
            bail!("no file dialog is in front");
        }
        if FILLING.load(Ordering::Acquire) {
            bail!("a dialog folder is already being applied");
        }
        let folder = state()
            .folder
            .clone()
            .context("no file-manager folder remembered yet")?;
        fill_dialog(fg, &folder)
    }
}

/// Whether the window in front is a file dialog right now.
pub fn foreground_is_dialog() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        !fg.0.is_null() && class_name(fg) == "#32770" && is_file_dialog(fg)
    }
}

/// Folder of the foreground window when it is a supported file manager.
fn file_manager_folder(hwnd: HWND, class: &str) -> Option<PathBuf> {
    match class {
        "CabinetWClass" => unsafe { explorer_folder(hwnd).ok() },
        "TTOTAL_CMD" => double_commander_folder(&window_title(hwnd)),
        // yazi and other TUIs can put their cwd in the terminal title.
        "org.wezfurlong.wezterm"
        | "ConsoleWindowClass"
        | "CASCADIA_HOSTING_WINDOW_CLASS"
        | "mintty" => path_title(&window_title(hwnd)),
        _ => None,
    }
}

/// Double Commander titles the window `name (C:\path\) - Double Commander 1.2`.
fn double_commander_folder(title: &str) -> Option<PathBuf> {
    let stem = title.split(" - Double Commander").next()?;
    let start = stem.rfind('(')? + 1;
    let end = stem.rfind(')')?;
    let path = PathBuf::from(stem.get(start..end)?.trim());
    path.is_dir().then_some(path)
}

/// A terminal title that is itself an existing directory (yazi's default).
fn path_title(title: &str) -> Option<PathBuf> {
    let path = PathBuf::from(title.trim());
    if path.is_absolute() && path.is_dir() {
        Some(path)
    } else {
        None
    }
}

fn window_title(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 1024];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

#[derive(Debug, PartialEq, Eq)]
struct CapturedControl {
    hwnd: isize,
    parent: isize,
    class: String,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct DialogControls {
    edit1: Option<isize>,
    button1: Option<isize>,
    filename_edit: Option<isize>,
    has_toolbar: bool,
    has_shell_view: bool,
}

impl DialogControls {
    fn is_file_dialog(&self) -> bool {
        // AHK uses Button1/Edit1, with Edit1 required. Keep the old shell
        // markers as an alternative so native dialogs without Button1 still work.
        self.edit1.is_some()
            && (self.button1.is_some() || (self.has_toolbar && self.has_shell_view))
    }
}

fn classify_dialog_controls(dialog: isize, controls: &[CapturedControl]) -> DialogControls {
    // EnumChildWindows order determines AHK's per-class ClassNN occurrence.
    let edit1 = controls.iter().find(|c| c.class == "Edit");
    let button1 = controls.iter().find(|c| c.class == "Button");

    // Preserve the previous direct ComboBoxEx32 -> ComboBox -> Edit chain. It
    // distinguishes the file name box even if an address-bar Edit is Edit1.
    let legacy_edit = controls
        .iter()
        .find(|c| c.parent == dialog && c.class == "ComboBoxEx32")
        .and_then(|combo_ex| {
            controls
                .iter()
                .find(|c| c.parent == combo_ex.hwnd && c.class == "ComboBox")
        })
        .and_then(|combo| {
            controls
                .iter()
                .find(|c| c.parent == combo.hwnd && c.class == "Edit")
        });
    let filename_edit = legacy_edit
        .filter(|edit| !is_address_bar(dialog, controls, edit))
        .or_else(|| edit1.filter(|edit| !is_address_bar(dialog, controls, edit)))
        .map(|edit| edit.hwnd);

    DialogControls {
        edit1: edit1.map(|c| c.hwnd),
        button1: button1.map(|c| c.hwnd),
        filename_edit,
        has_toolbar: controls.iter().any(|c| c.class == "ToolbarWindow32"),
        has_shell_view: controls
            .iter()
            .any(|c| matches!(c.class.as_str(), "DirectUIHWND" | "SysListView32")),
    }
}

fn is_address_bar(dialog: isize, controls: &[CapturedControl], edit: &CapturedControl) -> bool {
    let mut parent = edit.parent;
    for _ in 0..controls.len() {
        if parent == dialog {
            return false;
        }
        let Some(ancestor) = controls.iter().find(|c| c.hwnd == parent) else {
            // A disconnected capture is not a known file name control.
            return true;
        };
        if matches!(
            ancestor.class.as_str(),
            "Address Band Root" | "ReBarWindow32" | "ToolbarWindow32"
        ) {
            return true;
        }
        parent = ancestor.parent;
    }
    // A malformed parent cycle must fail closed.
    true
}

fn capture_dialog_controls(dialog: HWND) -> DialogControls {
    let mut captured = Vec::new();
    unsafe {
        let _ = EnumChildWindows(
            Some(dialog),
            Some(capture_child),
            LPARAM(&mut captured as *mut _ as isize),
        );
    }
    classify_dialog_controls(dialog.0 as isize, &captured)
}

unsafe extern "system" fn capture_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let controls = unsafe { &mut *(lparam.0 as *mut Vec<CapturedControl>) };
    controls.push(CapturedControl {
        hwnd: hwnd.0 as isize,
        parent: unsafe { GetParent(hwnd) }.map_or(0, |parent| parent.0 as isize),
        class: class_name(hwnd),
    });
    BOOL(1)
}

fn is_file_dialog(dialog: HWND) -> bool {
    class_name(dialog) == "#32770" && capture_dialog_controls(dialog).is_file_dialog()
}

/// Folder of the Explorer window with this HWND, via `ShellWindows`.
unsafe fn explorer_folder(hwnd: HWND) -> Result<PathBuf> {
    unsafe {
        com_init()?;
        let windows: IShellWindows = CoCreateInstance(&CLSID_SHELL_WINDOWS, None, CLSCTX_ALL)
            .context("cannot create the ShellWindows object")?;
        let count = windows.Count().context("cannot count shell windows")?;
        for i in 0..count {
            let mut index = VARIANT::default();
            {
                let var = &mut *index.Anonymous.Anonymous;
                var.vt = VT_I4;
                var.Anonymous.lVal = i;
            }
            let Ok(dispatch) = windows.Item(&index) else {
                continue;
            };
            let Ok(browser) = dispatch.cast::<IWebBrowser2>() else {
                continue;
            };
            let Ok(found) = browser.HWND() else {
                continue;
            };
            if found.0 != hwnd.0 as isize {
                continue;
            }
            let url = browser
                .LocationURL()
                .context("cannot read the location URL")?;
            return url_to_path(&url.to_string());
        }
        bail!("Explorer window not found in ShellWindows")
    }
}

fn url_to_path(url: &str) -> Result<PathBuf> {
    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // Long-path sized buffer: the two-call sizing form of PathCreateFromUrlW
    // does not report the needed length on this Windows version.
    let mut buf = vec![0u16; 32_768];
    let mut written = buf.len() as u32;
    unsafe {
        PathCreateFromUrlW(
            PCWSTR(wide.as_ptr()),
            PWSTR(buf.as_mut_ptr()),
            &mut written,
            0,
        )?
    };
    let text = String::from_utf16_lossy(&buf[..(written as usize).min(buf.len())]);
    let text = text.trim_end_matches('\0');
    if text.is_empty() {
        bail!("cannot turn `{url}` into a folder path");
    }
    Ok(PathBuf::from(text))
}

/// Navigate the dialog like QuickSwitch: focus its File name box, set and
/// verify the folder, post Enter through the dialog's message loop, then
/// restore the original suggested name.
fn fill_dialog(dialog: HWND, folder: &Path) -> Result<()> {
    unsafe {
        wait_modifiers_released();
        let _ = SetForegroundWindow(dialog);
        std::thread::sleep(Duration::from_millis(40));
        if GetForegroundWindow() != dialog {
            // Never change a control in whatever window happens to be in front.
            bail!("the dialog is not in front");
        }
        let Some(raw_edit) = capture_dialog_controls(dialog).filename_edit else {
            bail!("the dialog has no file name box");
        };
        let edit = HWND(raw_edit as *mut core::ffi::c_void);
        let old = control_text(edit).context("cannot read the original file name")?;
        let mut target = folder.to_string_lossy().trim_end_matches('\\').to_string();
        target.push('\\');

        for _ in 0..2 {
            focus_control(dialog, edit);
            set_control_text(edit, &target).context("cannot set the folder path")?;
            if control_text(edit).context("cannot verify the folder path")? == target {
                let navigation = control_enter(dialog, edit, &target)
                    .context("cannot press Enter in the dialog");
                std::thread::sleep(Duration::from_millis(50));
                focus_control(dialog, edit);
                set_control_text(edit, &old).context("cannot restore the original file name")?;
                if control_text(edit).context("cannot verify the original file name")? != old {
                    bail!("the dialog changed the restored file name");
                }
                navigation?;
                return Ok(());
            }
        }
        bail!("could not put the folder path into the file name box")
    }
}

/// A hung dialog must never hold the daemon (or its input hooks) indefinitely.
/// SendMessageTimeoutW returns delivery status separately from the message result.
unsafe fn send_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<LRESULT> {
    let mut result = 0usize;
    let status = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            250,
            Some(&mut result),
        )
    };
    if status.0 == 0 {
        bail!(
            "message {msg:#x} to window {:#x} failed or timed out",
            hwnd.0 as isize
        );
    }
    Ok(LRESULT(result as isize))
}

/// Focus a control inside a dialog of another process.
unsafe fn focus_control(dialog: HWND, control: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::WM_NEXTDLGCTL;
    unsafe {
        let _ = send_message(dialog, WM_NEXTDLGCTL, WPARAM(control.0 as usize), LPARAM(1));
    }
}

fn control_text(hwnd: HWND) -> Result<String> {
    use windows::Win32::UI::WindowsAndMessaging::WM_GETTEXT;
    let mut buf = vec![0u16; 32_768];
    let len = unsafe {
        send_message(
            hwnd,
            WM_GETTEXT,
            WPARAM(buf.len()),
            LPARAM(buf.as_mut_ptr() as isize),
        )
    }?;
    Ok(String::from_utf16_lossy(
        &buf[..(len.0.max(0) as usize).min(buf.len())],
    ))
}

fn set_control_text(hwnd: HWND, text: &str) -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::WM_SETTEXT;
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let result =
        unsafe { send_message(hwnd, WM_SETTEXT, WPARAM(0), LPARAM(wide.as_ptr() as isize)) }?;
    if result.0 == 0 {
        bail!("the control rejected WM_SETTEXT");
    }
    Ok(())
}

fn control_enter(dialog: HWND, edit: HWND, expected_text: &str) -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, GUITHREADINFO, WM_KEYDOWN,
        WM_KEYUP,
    };
    unsafe {
        if !expected_text.ends_with('\\') || !Path::new(expected_text).is_dir() {
            bail!("refusing to accept anything but an existing folder path");
        }
        if control_text(edit)? != expected_text {
            bail!("the file name box changed before Enter");
        }
        if GetForegroundWindow() != dialog {
            bail!("the dialog lost foreground before Enter");
        }
        let thread = GetWindowThreadProcessId(dialog, None);
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut info).context("cannot inspect the dialog keyboard focus")?;
        if info.hwndFocus != edit {
            bail!("the file name box lost focus before Enter");
        }

        // Posted keys go through the dialog thread's IsDialogMessage loop;
        // SendMessage would deliver them straight to Edit and only flash it.
        PostMessageW(
            Some(edit),
            WM_KEYDOWN,
            WPARAM(VK_RETURN.0 as usize),
            LPARAM(0x001C_0001),
        )?;
        PostMessageW(
            Some(edit),
            WM_KEYUP,
            WPARAM(VK_RETURN.0 as usize),
            LPARAM(0xC01C_0001),
        )?;
    }
    Ok(())
}

fn wait_modifiers_released() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_SHIFT};
    for _ in 0..20 {
        let down = unsafe {
            GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
                || GetAsyncKeyState(VK_MENU.0 as i32) < 0
                || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0
        };
        if !down {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cabinets() -> Vec<HWND> {
        use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
        unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            if class_name(hwnd) == "CabinetWClass" {
                out.push(hwnd);
            }
            BOOL(1)
        }
        let mut out = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
        }
        out
    }

    fn captured(hwnd: isize, parent: isize, class: &str) -> CapturedControl {
        CapturedControl {
            hwnd,
            parent,
            class: class.to_owned(),
        }
    }

    #[test]
    fn legacy_combo_chain_selects_file_name_instead_of_address_bar() {
        let controls = vec![
            captured(2, 1, "ReBarWindow32"),
            captured(3, 2, "ComboBoxEx32"),
            captured(4, 3, "ComboBox"),
            captured(5, 4, "Edit"), // Address bar: AHK Edit1 in this capture.
            captured(6, 1, "ComboBoxEx32"),
            captured(7, 6, "ComboBox"),
            captured(8, 7, "Edit"), // Existing file name chain.
            captured(9, 1, "ToolbarWindow32"),
            captured(10, 1, "DirectUIHWND"),
        ];
        let dialog = classify_dialog_controls(1, &controls);
        assert_eq!(dialog.edit1, Some(5));
        assert_eq!(dialog.filename_edit, Some(8));
        assert!(dialog.is_file_dialog()); // Legacy markers need no Button1.
    }

    #[test]
    fn ahk_edit1_and_button1_use_per_class_occurrences() {
        let controls = vec![
            captured(2, 1, "Static"),
            captured(3, 1, "Edit"),
            captured(4, 1, "Button"),
            captured(5, 1, "Edit"),
            captured(6, 1, "Button"),
        ];
        let dialog = classify_dialog_controls(1, &controls);
        assert_eq!(dialog.edit1, Some(3));
        assert_eq!(dialog.button1, Some(4));
        assert_eq!(dialog.filename_edit, Some(3));
        assert!(dialog.is_file_dialog()); // AHK path needs no shell markers.
    }

    #[test]
    fn address_bar_edit1_is_never_a_file_name_fallback() {
        let controls = vec![
            captured(2, 1, "ReBarWindow32"),
            captured(3, 2, "ComboBoxEx32"),
            captured(4, 3, "ComboBox"),
            captured(5, 4, "Edit"),
            captured(6, 1, "Button"),
        ];
        let dialog = classify_dialog_controls(1, &controls);
        assert_eq!(dialog.edit1, Some(5));
        assert_eq!(dialog.filename_edit, None);
    }

    #[test]
    fn auto_fill_runs_once_per_dialog_activation() {
        let mut st = State {
            folder: None,
            dialog: 0,
        };
        assert!(st.dialog_activation(Some(10)));
        assert!(!st.dialog_activation(Some(10)));
        assert!(!st.dialog_activation(None));
        assert!(st.dialog_activation(Some(10)));
        assert!(!st.dialog_activation(Some(10)));
        assert!(st.dialog_activation(Some(11)));
    }

    #[test]
    fn auto_fill_does_not_block_the_daemon() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let started = std::time::Instant::now();
        spawn_fill(
            HWND(std::ptr::dangling_mut::<core::ffi::c_void>()),
            PathBuf::from("folder"),
            move |_, _| {
                std::thread::sleep(Duration::from_millis(300));
                done_tx.send(()).unwrap();
                Ok(())
            },
        );
        assert!(started.elapsed() < Duration::from_millis(100));
        done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    }

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(
            url_to_path("file:///C:/Users/User/Share").unwrap(),
            PathBuf::from(r"C:\Users\User\Share")
        );
        assert_eq!(
            url_to_path("file:///C:/Program%20Files").unwrap(),
            PathBuf::from(r"C:\Program Files")
        );
        assert!(url_to_path("not a url").is_err());
    }

    #[test]
    fn parses_file_manager_titles() {
        assert_eq!(
            double_commander_folder(r"registry (C:\Windows\) - Double Commander 1.2.9~395"),
            Some(PathBuf::from(r"C:\Windows\"))
        );
        assert_eq!(
            double_commander_folder(r"C:\Windows - Double Commander 1.0"),
            None
        );
        assert_eq!(
            path_title(r"C:\Windows"),
            Some(PathBuf::from(r"C:\Windows"))
        );
        assert_eq!(path_title("[1/3] OC | Roadmap item 4"), None);
    }

    #[test]
    #[ignore = "opens and closes a real Explorer window"]
    #[allow(clippy::zombie_processes)] // Explorer keeps running after WM_CLOSE.
    fn reads_an_explorer_window_folder() {
        use windows::Win32::Foundation::WPARAM;
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

        let before = cabinets();
        std::process::Command::new("explorer.exe")
            .arg(r"C:\Windows")
            .spawn()
            .expect("start Explorer");
        let mut found = None;
        for _ in 0..40 {
            found = cabinets()
                .into_iter()
                .find(|h| !before.iter().any(|old| old.0 == h.0));
            if found.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let hwnd = found.expect("the new Explorer window");
        let mut folder = None;
        for _ in 0..30 {
            match unsafe { explorer_folder(hwnd) } {
                Ok(f) => {
                    folder = Some(f);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        assert_eq!(
            folder.expect("read the folder"),
            PathBuf::from(r"C:\Windows")
        );
    }

    #[test]
    #[ignore = "opens and cancels a real Save As dialog on the interactive desktop"]
    fn save_as_navigates_and_restores_suggested_name() {
        use windows::Win32::System::Com::Marshal::CoMarshalInterThreadInterfaceInStream;
        use windows::Win32::System::Com::StructuredStorage::CoGetInterfaceAndReleaseStream;
        use windows::Win32::System::Com::{CoTaskMemFree, IStream};
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::Shell::{
            FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
            SIGDN_FILESYSPATH,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_COMMAND,
        };

        unsafe extern "system" fn find_dialog(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid == unsafe { GetCurrentProcessId() }
                && class_name(hwnd) == "#32770"
                && is_file_dialog(hwnd)
            {
                unsafe { *(lparam.0 as *mut Option<HWND>) = Some(hwnd) };
                return BOOL(0);
            }
            BOOL(1)
        }

        let original = "quick-switch-original-do-not-save.txt";
        let worker_original = original.to_owned();
        let (stream_tx, stream_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || -> Result<()> {
            unsafe {
                com_init()?;
                let native: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
                let initial_dir: Vec<u16> = r"C:\".encode_utf16().chain([0]).collect();
                let initial: IShellItem =
                    SHCreateItemFromParsingName(PCWSTR(initial_dir.as_ptr()), None)?;
                native.SetFolder(&initial)?;
                let name: Vec<u16> = worker_original.encode_utf16().chain([0]).collect();
                native.SetFileName(PCWSTR(name.as_ptr()))?;
                let stream = CoMarshalInterThreadInterfaceInStream(&IFileSaveDialog::IID, &native)?;
                // The marshal stream is explicitly a one-shot cross-thread
                // handoff; windows-rs raw interface pointers are not Send.
                stream_tx
                    .send(stream.into_raw() as isize)
                    .expect("send the dialog COM stream");
                if native.Show(None).is_ok() {
                    bail!("the test dialog was accepted instead of cancelled");
                }
                Ok(())
            }
        });

        unsafe { com_init().unwrap() };
        let raw_stream = stream_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("receive the dialog COM stream");
        let stream = unsafe { IStream::from_raw(raw_stream as *mut core::ffi::c_void) };
        let native: IFileSaveDialog = unsafe { CoGetInterfaceAndReleaseStream(&stream).unwrap() };
        // CoGetInterfaceAndReleaseStream already released the marshal stream.
        std::mem::forget(stream);
        let native_folder = || -> Result<PathBuf> {
            let folder = unsafe { native.GetFolder()? };
            let path = unsafe { folder.GetDisplayName(SIGDN_FILESYSPATH)? };
            let text = unsafe { path.to_string()? };
            unsafe { CoTaskMemFree(Some(path.0 as *const core::ffi::c_void)) };
            Ok(PathBuf::from(text))
        };

        let mut dialog = None;
        for _ in 0..100 {
            unsafe {
                let _ = EnumWindows(Some(find_dialog), LPARAM(&mut dialog as *mut _ as isize));
            }
            if dialog.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let dialog = dialog.expect("the Save As dialog did not appear");
        let target = PathBuf::from(r"C:\Windows");
        let result = (|| {
            let raw_edit = capture_dialog_controls(dialog)
                .filename_edit
                .context("the Save As dialog has no file name box")?;
            let edit = HWND(raw_edit as *mut core::ffi::c_void);
            if control_text(edit)? != original {
                bail!("the Save As dialog did not show its suggested name");
            }
            fill_dialog(dialog, &target)?;
            if control_text(edit)? != original {
                bail!("the suggested name was not restored");
            }
            let mut current = native_folder()?;
            for _ in 0..40 {
                if current == target {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
                current = native_folder()?;
            }
            if current != target {
                bail!("the live Save As dialog is in `{}`", current.display());
            }
            Ok(())
        })();
        let _ = unsafe {
            PostMessageW(
                Some(dialog),
                WM_COMMAND,
                WPARAM(2), // IDCANCEL
                LPARAM(0),
            )
        };
        let native_result = worker.join().expect("the Save As dialog worker panicked");
        result.unwrap();
        native_result.unwrap();
    }
}
