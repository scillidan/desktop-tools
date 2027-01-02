# desktop-tools

Windows desktop tools, merged into one Cargo workspace. Functional domains are **window / screen / keyboard / taskbar**. A domain is a code, configuration and menu boundary, not necessarily a separate process. Native tools appear before external integrations in documentation, code registration and tray menus.

Authors: Kimi-K3.1-Pro🧙, scillidan🤡

[`MERGE.md`](MERGE.md) records architecture and maintenance constraints. [`TODO.md`](TODO.md) tracks unresolved work and unconfirmed physical acceptance only.

## Current plugins

Native window/screen/keyboard/taskbar tools first, then external GoldenDict integrations:

1. `window-tools`
2. `screen-tools`
3. `taskbar-tools`
4. `keyboard-keymap`
5. `keyboard-auto-switch-back`
6. `keyboard-locker`
7. `keyboard-switch`
8. `keyboard-shell`
9. `goldendict-auto-search` (external)
10. `goldendict-search-in-group` (external)

`window-tools` is one hosted process and one standalone executable, but its Window menu and code are divided into native modules:

- `window-rectangle`: snap/center/display geometry, two-window `swapWindows` and state;
- `window-resize`: Sizer, resize presets and DWM window zoom (`window-scale.toml`);
- `window-mouse-drag`: modifier-drag state and mouse hook;
- `window-on-top-bottom`: topmost/bottommost pins and shared cleanup;
- `window-maximize-minimize`: maximize/restore/minimize;
- `window-app-switch`: same-application window cycling;
- `window-quick-switch`: file-dialog folder tracking and navigation;
- `window-virtual-desktops`: native virtual desktops;
- `window-start-up`: ensure a configured application set is running and placed;
- `window-app-toggle` (external, after native modules): focus or launch the
  configured Double Commander/WezTerm application via `window-app-toggle.toml`;
- `window-core`: internal domain primitives and narrow query interfaces;
- `window-tools`: composition root, hooks, configuration, CLI, host IPC and tray.

The modules share suspend/reload/undo and do not add independent processes or per-module Enable/Restart switches. App Toggle ships no enabled applications or bindings; its reference contains commented examples to copy into the user patch. Bare `wezterm-gui.exe` and `doublecmd.exe` image names match any installation and launch through PATH. An absolute `exe` instead restricts matching to that canonical installation (including Scoop `current` aliases); an absolute `command` supports applications not on PATH. App Toggle restores minimized targets and returns to the previous window before minimizing the current target. WezTerm selects the topmost existing window rather than cycling; its default `args = []` no longer passes the daemon's `--cwd.` override. Its ordinary hotkey uses no-repeat registration; `Win+E` uses the low-level hook to suppress Explorer and auto-repeat. A binding is skipped with a warning when its configured executable or launcher is absent, so it cannot swallow the key for an unavailable target. Shell Keys retains its other 66 default suppressions and no longer owns `Win+E`. Rectangle's `swapWindows` action immediately exchanges the complete visible/outer rectangles of the two most recently focused eligible windows. Pressing it again swaps them back; swaps never enter global Undo and need no armed selection or Esc handling. The approved default is `Ctrl+Win+Alt+X`; custom bindings belong in `window-rectangle.toml`. Existing configuration files are not rewritten by upgrades.

Quick Switch watches the latest file-manager folder but navigates a native `#32770` file dialog only once per activation. It identifies the file-name Edit rather than the address bar, sets and reads back the complete folder path, then posts Enter with the correct scan code only after verifying an existing directory, dialog foreground and Edit focus. Posted keys pass through the dialog thread's `IsDialogMessage` handling instead of being delivered directly to the Edit; the original suggested file name is then restored and read back. It does not use IDOK, `BM_CLICK` or global `SendInput`. Success or failure does not trigger another automatic attempt until focus leaves and returns to that dialog; the manual `fileDialog` binding remains available. Custom/non-native dialogs and dialogs that reject control access are not claimed as supported. Shell Keys documents the Windows function of every default suppression inline in `keyboard-shell.toml` without changing the binding set.

With Keyboard Switch's Swap ESC/CapsLock enabled, startup and Restart clear a stale native CapsLock toggle and verify the cleared state before installing the low-level hook. No background CapsLock polling or injected-input policy change is added.

### Window CLI and automatic placement

Use the existing Rectangle placement presets through the one-shot CLI; arbitrary `x,y,w,h` coordinates are not accepted:

```powershell
window-tools --action moveToCenter
window-tools --action moveToLeft --pid 1234 --wait-ms 5000
```

`--pid` requires `--action`; `--wait-ms` requires `--pid` and accepts `0..=60000`. An explicit PID must produce a usable window within that bounded wait, otherwise the command fails instead of falling back to the foreground or last-active window. One-shot commands load the effective layered configuration and do not require the daemon.

Rectangle can also place a matching application's new main window once:

```toml
[apps.sublime]
exe = 'sublime_text.exe'
place = 'moveToCenter' # optional; any Rectangle placement except swapWindows
desktop = 'current'    # optional; or a desktop number 1..9
```

Rectangle accepts a bare executable image name to match any installation, or an absolute path to match only one. No application rules are enabled by default; add personal rules such as this Sublime example only in the user patch. Existing windows at daemon startup, owned dialogs such as save confirmations, and new tabs are not rearranged; a second unowned main window still matches. `desktop = 'current'` moves the window only when it appears and does not follow later desktop switches. Automatic placement targets the monitor containing the mouse pointer when the new window is handled, rather than whichever monitor the new process initially chose. One next-poll correction is allowed only if the application moved that new window away from the original target monitor during initialization; later manual moves are not tracked. Automatic placement does not add Undo history or change the interactive half-screen cycling state. Generic Win32 events cannot reliably distinguish an ordinary new window from a tab the user dragged out into a new top-level window, so the latter may also match; no title, coordinate or timing heuristic is used.

Start Up is configured in `window-start-up.toml`. The default contains only `Ctrl+Alt+Win+F11` and no applications:

```toml
[bindings]
'ctrl+alt+win+f11' = 'startUp'

[apps.wezterm]
exe = 'C:\path\to\wezterm-gui.exe'
args = []
place = 'moveToLeft'
desktop = 'current'
# command = 'C:\absolute\optional-launcher.exe' # defaults to exe
```

Start Up accepts an absolute executable path to select one installation, or a bare executable file name to launch through PATH and match that image name across installations. The hotkey ensures each configured app is running: existing matching processes stay open and only have one usable window placed; missing apps launch once. An inaccessible process path or an existing process without a usable window is reported without launching a duplicate. After a launch, Start Up waits up to 15 seconds for one new usable main window and applies its own placement before Rectangle. Later windows of that app belong to Rectangle. Repeated hotkeys cannot start another batch while launch work is active, and later batches reuse successful apps while retrying only missing/failed ones. It never sends `WM_CLOSE` or force-kills a configured app; errors are logged and reflected in tray/host status.

`screen-tools` retains the frame, Draw, Capture, OCR, Record and Flameshot handoff behavior from Screen Tools. Hosted mode has no second tray or legacy Quit hotkey and uses the original Win32 loop with a custom IPC wakeup. Suspend releases Screen hotkeys without changing Window/Keyboard/Taskbar. During Flameshot handoff, Screen releases its global hotkeys except Power so the external editor receives its own shortcuts, and reuses an existing Flameshot daemon. Hosted notifications use the host; standalone retains its own tray. Recording and audio live in `screen-record`; monitor power and window recovery live in `screen-power`; pixel capture, clipboard and PNG operations live in `screen-capture`; recognition, text layout, external engines and automatic OCR live in `screen-ocr`; frames, selection, OCR masks, pins and virtual-desktop frame coordination live in `screen-draw`; external annotation process/session handling lives in `flameshot-handoff`, with Frame visibility callbacks kept in Draw. Extraction preserves one process and coordinated capture/overlay/recording lifecycle. Global actions that require a visible Frame return their complete key chord to the foreground application when no Frame is visible; Power and external Flameshot handoff remain independent. A focused Pin uses its original pixels: `Ctrl+C` copies and closes the Pin/Frame, `Ctrl+S` opens Save As, and `Ctrl+Shift+S` quick-saves; saving keeps the Pin.

Screen has alphabetically ordered native **Capture / Draw / OCR / Power / Record** submenus, followed by the external **Flameshot Handoff** entry. Each has a grey description, separator and its own edit entry. Their files are `screen-capture.toml`, `screen-draw.toml`, `screen-ocr.toml`, `screen-power.toml`, `screen-record.toml` and `screen-flameshot.toml`. The transitional `screen-actions.toml` is no longer read at runtime or shown in the menu; it remains an untouched one-time import source. Scale moved to `window-scale.toml` without rewriting `window-resize.toml` or the old source. The old aggregate `screen-tools.toml` migrates once to these files and is retained as `screen-tools.legacy.toml`; existing feature files are not overwritten. All files share one hotkey namespace and reload atomically. New captures use `Pictures\screen-tools` and recordings use `Videos\screen-tools`; old output files stay in place.

`goldendict-search-in-group` supports multi-step hotkeys such as `ctrl+alt+shift+z > ctrl+alt+shift+z` in a group binding. Kit registers each unique combo once and matches up to 400 ms between steps; every step requires Ctrl, Alt or Win, auto-repeat does not advance the sequence, and ambiguous prefixes are rejected. Hotkeys use canonical modifier names and `>` sequences, not sigil or doubled-character shorthand. Create groups in GoldenDict before putting their exact names in either TOML. The shipped group lists are empty; comments use `default` and `translate` as examples, and an empty Auto-search group searches all dictionaries.

Group queries pass both `--group-name` and `--popup-group-name` because GoldenDict 1.5.x queries the main window on cold start even for popup-group requests and chooses the window itself for warm-start queries. GoldenDict instances are never stopped automatically; the plugins only launch or forward queries. Explorer binding uses the actual eligible foreground window, including keyboard/task-view focus changes, and rejects taskbars, desktop/task-switcher surfaces, shell flyouts and desktop-tools windows rather than binding whatever is under the mouse.

`taskbar-tools` retains its two worker-based features in `taskbar-center` and `taskbar-hidden`, with automatic reload, group suspend and restore-on-exit. The former `taskbar-pin` simulated-drag button ordering feature is removed; its old `taskbar-pin.toml` is left untouched on disk and is no longer read. Remaining features each have their own `taskbar-<feature>.toml`, submenu and edit entry. `taskbar-core` holds shared Explorer and migration primitives. Standalone retains `--inspect`, its own tray and Start with Windows; hosted errors use the host notification path.

Each Window module has its own schema, defaults, tests and `window-<module>.toml` edit entry. Root-only actions such as Undo live in `window-actions.toml`. Window, Screen and Taskbar migrate an old aggregate TOML once: existing feature files win, missing effective settings are materialized, and the aggregate is renamed to a `.legacy.toml` backup. Runtime and menus no longer use the aggregate. Each domain's files share one hotkey namespace: duplicates are rejected, and an invalid file leaves the complete previous domain configuration active.

Each plugin still has its own `plugin.toml` and config file. `group` controls menu ownership; `external = true` places an integration after native tools in the same group. Nested plugin wrappers show process status in their labels; inside, an optional manifest `description` and separator replace duplicate status, version and restart counters. Single-plugin groups put the process status on the group title itself, such as `Window (running)`, without adding a duplicate plugin layer; multi-plugin groups retain per-plugin wrappers. Every Window feature submenu also has a separator after its grey description. Suspend temporarily pauses hooks without stopping the process; Disable persistently stops the plugin and performs normal cleanup. Window, Screen and Taskbar have no aggregate config entry; Window instead has a root-only action config entry, while every feature entry edits its own TOML.

The host gives each plugin its own kill-on-close Job so Disable, Restart and host exit clean up plugin-owned descendants. User applications launched by Window App Toggle or Start Up explicitly break away from that Job and remain open when the plugin or host exits.

Manifest API remains 1. Newline-JSON wire protocol v3 adds nested submenus; host and all plugins must come from the same staged package.

## Icons

All 11 executables embed a shared rounded-keycap identity and use the same glyph for their standalone tray. Desktop is `D`, Window `W`, Screen `S`, Taskbar `T`; Keyboard and GoldenDict keep their function-specific letters and palettes. Suspended icons are grey, errors add a red badge, disabled/locked icons add a grey slash, and Window's transient reload success keeps its yellow badge. The host icon reflects plugin failure or an entirely disabled suite. A disabled standalone process has no tray icon.

`crates/kit/src/icon.rs` is the only renderer. Regenerate every checked-in asset and verify all 11 executable assets with:

```powershell
cargo run -p kit --example icons --target-dir target
cargo test -p kit every_executable_asset_matches_the_shared_renderer --target-dir target
```

Each ICO contains 16/20/24/32/48/256-pixel entries. `build.rs` embeds the normal icon in every exe; Screen additionally embeds Suspended/Error/Disabled resources for its native tray and Frame window class. Staging needs no icon sidecar files.

## Build and test

```powershell
powershell -ExecutionPolicy Bypass -File.\scripts\verify.ps1
```

The script enforces the repository-local `target` directory, then runs fmt, workspace tests, clippy, a release build and staging. Close running instances before staging so Windows can replace the executables.

Flat runtime layout:

```text
stage\
  desktop-tools.exe
  plugins\
    window-tools\...
    screen-tools\...
    taskbar-tools\...
    keyboard-keymap\...
    keyboard-shell\...
    keyboard-locker\...
    keyboard-switch\...
    keyboard-auto-switch-back\...
    goldendict-search-in-group\...
    goldendict-auto-search\...
```

Build one distribution archive with:

```powershell
powershell -ExecutionPolicy Bypass -File.\scripts\package.ps1
```

The script runs the full verification and stage pipeline, refuses to package a running repo-local executable, and writes `dist/desktop-tools-<version>-win64.zip` plus its SHA-256 file. The archive contains no user profile.

## Install and external tools

Install from the `pile` Scoop bucket:

```powershell
scoop bucket add pile https://github.com/scillidan/scoop-pile
scoop install pile/desktop-tools
```

Or download `desktop-tools-<version>-win64.zip` from [Releases](https://github.com/scillidan/desktop-tools/releases), verify the adjacent SHA-256 file, extract it into a stable directory and run `desktop-tools.exe`. All ten plugins are enabled for a fresh profile. Use the tray's **Start with Windows** entry only after choosing the final install location.

The native window, taskbar, keyboard and Windows OCR features need no additional application. Recording needs `ffmpeg`; the optional RapidOCR and Tesseract engines need `uv` and `tesseract` respectively. GoldenDict integration and Flameshot handoff need those applications and their paths in the corresponding TOML files.

With Scoop, exit the host and use `scoop update desktop-tools` or `scoop uninstall desktop-tools`; its persisted profile is retained. For a manual zip upgrade, exit the host, replace the program files, and restart without deleting the profile. For manual uninstall, disable **Start with Windows**, exit the host, and remove the program directory; remove the profile separately only if its settings are no longer wanted.

**Upgrading a Scoop v0.1.0 installation:** before updating, close Desktop Tools and copy the contents of `Scoop\persist\desktop-tools\Profile\User` into the new sibling `Scoop\persist\desktop-tools\config`. Scoop does not copy data when a manifest changes its persist target. Keep the old directory as a rollback copy. Fresh installations and ordinary zip installations need no manual migration.

Run `stage\desktop-tools.exe`, optionally with `--profile <dir>`. Profile priority is `--profile` > `DTTOOLS_PROFILE` > legacy `KBTOOLS_PROFILE` > an existing `config` beside the executable (with legacy `Profile\User` fallback) > an existing `%APPDATA%\desktop-tools\config` or its legacy `Profile\User`, with `config` as the fresh-install default. A relative explicit path is made absolute, and the host passes one absolute profile to every plugin. Release zips contain no profile, so ordinary manual installs use the Windows directory; creating `config` beside the exe opts into portable mode. Scoop persists that same portable directory. The top-level **Open Profile Folder** menu entry opens the exact selected directory. Enabling the new host's Windows autostart removes known legacy host and standalone Window/Taskbar Run entries to prevent duplicate workers.

Every user config is a patch over the shipped defaults: omitted values inherit, tables merge recursively, and arrays replace the default array (`[]` clears it). Key Map ships no active text replacements; its reference contains commented examples to copy into the user patch. Generated `defaults\<name>.toml` files show the complete system values and setting documentation; user patches contain values only. Disable a default Window hotkey with `"combo" = "none"`; deleting that override inherits the default again. Set a personal Key Map trigger to `false` to disable it, and restore its text value to re-enable it. Loading does not rewrite user files with merged output. Path and executable settings accept `${env:NAME}` environment expansion (for example `${env:USERHOME}/Videos`); unknown or malformed variables remain literal.

`core.toml` is the single suite config for `[host]`, `[editor]` and `[plugins]`. An empty editor command falls back to `EDITOR`, `VISUAL`, then Notepad. Every Edit config opens the default reference and user file together when a reference exists. Restarting a disabled plugin enables and persists it without discarding editor settings. Hotkeys use canonical `ctrl+alt+...` names and `>` sequences; AHK sigils and doubled-character shorthand are not supported.

## Follow-up

Unresolved fixes, unconfirmed physical acceptance, default-policy decisions and planned features are tracked in [TODO.md](TODO.md). Conditional technical debt and integration warnings remain in [MERGE.md](MERGE.md#deferred-boundaries-and-warnings).
