# desktop-tools architecture and maintenance

This document retains constraints that affect future code. Unresolved work and physical acceptance gates belong in `TODO.md`. Build results, release metadata and completed phase logs are intentionally not recorded here.

## Runtime boundaries

- The suite has one host/tray and ten out-of-process executable plugins. Functional groups own code, configuration and menus; they do not each imply another process. Do not replace this with DLL plugins, a monolithic process, per-plugin trays or host-mediated hotkey dispatch.
- Every plugin supports hosted and standalone modes. Hosted mode uses `--profile <dir> --plugin --no-tray`; stdout is newline-JSON protocol only and diagnostics go to stderr. Hosted notifications use the host tray. Manifest API 1 and IPC wire v3 require host and plugins from one staged build.
- Each hosted plugin has its own kill-on-close Job with silent breakaway enabled. Window-launched user applications use `CREATE_BREAKAWAY_FROM_JOB`; plugin-owned descendants remain managed. Stop gracefully with a bounded timeout before force-killing the plugin Job, without blocking the host UI thread.
- Lifecycle state is shared between hosted and standalone menus. Suspend is temporary hook/feature suspension; Disable is persistent process removal with graceful cleanup. Restart remains the process/hook recovery action.
- The keyboard locker publishes lock state. Other low-level hooks pass input while it is set, regardless of hook installation order. Non-idempotent hotkeys swallow auto-repeat without dispatching again.

## Domain ownership

### Window

`window-tools` is one process and composition root. Rectangle, Resize, Mouse Drag, On Top/Bottom, Maximize/Minimize, App Window Switch, Quick Switch, Virtual Desktops, Start Up and App Toggle are libraries/feature modules, not independent plugins. `window-core` contains domain primitives and narrow query traits; feature crates must not depend back on `window-tools`.

The modules share hooks, the Win32 loop, foreground-window state and atomic reload. Their TOML files share one hotkey namespace. Root-only actions and Undo live in `window-actions.toml`; do not add per-module process lifecycle switches. Legacy aggregate configuration is imported once without overwriting existing feature files.

Behavior contracts that must not regress:

- `swapWindows` immediately exchanges the two most recently focused eligible windows; another press reverses it. It uses current rectangles and per-window DWM insets, preserves the two visible slots across monitors/DPIs and never writes global Undo.
- Automatic Rectangle and Start Up placement uses the pointer's monitor when handling a new unowned main window. Owned dialogs are excluded, while a second main window remains eligible. Rectangle permits one next-poll correction only when the new window left its original target monitor during application initialization; it never keeps following later manual moves. Interactive Rectangle actions remain relative to their target window. Generic Win32 events cannot reliably distinguish dragged-out tabs from other new top-level windows; do not add title, coordinate or timing guesses. A virtual-desktop move failure must not skip rectangle placement.
- Start Up is ensure-running. Existing matching processes stay alive and receive placement; only missing applications launch. Absolute executable paths identify one installation; bare executable file names launch through PATH and match that image name across installations. Inspection failure or an unusable existing window must not cause a duplicate or force-kill.
- App Toggle accepts a canonical absolute path or bare executable image name. Launch uses an executable plus argument list, not a shell command. A missing target/launcher must leave its hotkey available to other applications. Focus/restore uses the shared Win32 focus helper; elevated windows and foreground-lock failures are reported.
- Quick Switch attempts automatic navigation once per native-dialog activation and remembers only the latest eligible file-manager folder. It verifies the directory, dialog foreground and file-name Edit focus before posting Enter with the correct scan code, then restores the suggested file name. Custom/non-native dialogs are unsupported.

### Screen

`screen-tools` is one process with Draw, Capture, OCR, Record, Power and Flameshot Handoff modules. These modules share a live selection and cross-feature state; do not split them into processes without an explicit selection-session protocol and physical test matrix. Use typed interfaces, not a generic event bus.

Recording blocks incompatible actions, capture dismisses stale OCR masks and retargeting restarts auto OCR. Configuration follows the same feature boundaries and reloads atomically. The ordinary image editor belongs to Capture; Flameshot handoff owns only its external process/session behavior and stops only a daemon it started.

Pin frame (click-through), Pin screenshot and window Always on top are distinct features. A focused Pin copies its original pixels. `Ctrl+C` writes image formats (`CF_DIB`/`CF_BITMAP`); file-manager paste would require `CF_HDROP` and must not be emulated with temporary files without an explicit requirement. Existing PNG save actions remain the file-producing path.

### Keyboard

Keyboard Locker, Switch, Auto Switch Back, Shell Keys, Key Map and both GoldenDict integrations remain separate processes. Combining their hooks/message loops would remove independent lifecycle controls and fault isolation.

- Shell Keys owns shell suppression only. It offers a matched key to the remaining low-level hook chain before preserving suppression, so a Window binding works regardless of process start order. It has no text-replacement state.
- Key Map owns exact, case-sensitive literal trigger → static Unicode replacement. It uses no clipboard, dynamic scripting or implicit terminator. Prefix-overlapping replacements use the bounded rewrite engine; invalid reloads retain the previous valid recognizer. Never log the in-memory trigger buffer. IME-composed triggers and higher-integrity targets are not claimed without separate verification.
- Both GoldenDict plugins explicitly apply their configured groups. They launch or forward queries but never stop GoldenDict automatically; the former `idle_exit` feature could not safely own a main instance after its launcher exited.
- Explorer binding uses the eligible foreground window, not the pointer's window. Taskbars, desktop, switchers, shell flyouts, cloaked/tool/no-activate windows and desktop-tools-owned windows are ineligible.

### Taskbar

`taskbar-tools` owns UIA mutex, centering/registry restoration, hidden-taskbar restoration and diagnostics. Simulated-drag `taskbar-pin` button ordering was removed and is not reintroduced; Windows pinned shortcuts, Always-on-top pins and screen Pins are unrelated and stay. Hosted diagnostics use stderr, never stdout or modal message boxes. Do not rewrite behavior-sensitive UIA/COM or geometry code for style.

## Configuration and profiles

- Every user TOML is a sparse patch over shipped defaults. Tables merge recursively, scalars replace, arrays replace wholesale and `[]` clears an array. Loading never writes merged output into user files. Complete commented references are generated under `config\defaults`; user patches contain values only.
- App Toggle ships no enabled applications or bindings, Rectangle no application rules, Start Up no applications, GoldenDict no personal groups, and Key Map no active replacements. Examples remain commented. Review other policy-changing defaults explicitly rather than hiding changes in example cleanup.
- Window uses `none`/`false` to disable shipped bindings. Key Map uses `false` to disable a mapping. Modifier normalization applies to Window hotkeys, never literal Key Map triggers.
- Shared hotkey namespaces reload atomically: an invalid file leaves the complete previous domain configuration active. Persistence writes only explicit differences. Legacy aggregate files are imported once, existing destinations win, and sources remain as non-overwriting `.legacy.toml` backups.
- Profile priority is `--profile` > `DTTOOLS_PROFILE` > legacy `KBTOOLS_PROFILE` > existing executable-adjacent `config` (legacy `Profile/User` fallback) > existing `%APPDATA%\desktop-tools\config` (legacy fallback), with `config` as the fresh default. The host resolves one absolute path and passes it to every child.
- Release archives contain no profile. Creating `config` beside the executable selects portable mode; Scoop persists that directory. Preserve legacy profiles and migration sources. Autostart must leave one quoted host Run entry, not duplicate hosts/workers.
- Path and executable settings support `${env:NAME}` expansion. Unknown or malformed variables remain literal; `$NAME`, `${NAME}` and `%NAME%` are not expanded. Never apply expansion to arbitrary text such as Key Map triggers.

## Build and verification

Use `scripts/verify.ps1` for fmt, workspace tests, Clippy with warnings denied, release and staging; use `scripts/package.ps1` for distribution. Both force the repository-local `target`. Do not let a global Cargo target supply stale binaries.

Before physical handoff, stop the owning old processes safely, build once, stage the complete host/plugin set and run those exact executables. Unit tests and IPC probes cannot sign off hotkeys, hooks, tray state, focus, geometry, clipboard, OCR, recording, layouts, virtual desktops, process lifetime or Explorer/UIA behavior.

Import behavior-sensitive Win32/UIA/hook/OCR/recording code before refactoring it. Do not merge the different resize-spec languages or deduplicate geometry merely because types share a name.

## Deferred boundaries and warnings

- Rejected: DLL plugins, one monolithic binary, per-plugin trays, one giant runtime config, centralized host-mediated hotkeys and automatic deletion of old capture/recording output.
- Split Screen processes only when independent installation/lifecycle or fault isolation justifies a selection-session protocol. Merge Keyboard processes only for a concrete user benefit with equivalent lifecycle and fault boundaries.
- Upgrade capture to Graphics Capture only if DirectComposition regions are observed black/stale. Upgrade recording from `gdigrab` to Desktop Duplication when full-screen frame rate requires it. Existing `shortcut:` comments retain their upgrade triggers.
- Background/window-targeted OCR requires proof that the requested pixels are available. Occluded, minimized or invisible windows are not supported merely because a window was selected.
- OBS integration remains staged work: native FFmpeg stays the default; never auto-launch OBS, store its password in TOML, expose an unredacted WebSocket URL, use recording `toggle`, adopt/stop a pre-existing recording or fall back to FFmpeg after an OBS failure. Geometry writes require a separate coordinate design and fail closed on unparsable output.
- The host is Windows-first. Existing standalone X11 behavior remains where present, but no Linux regression is claimed without its own checks. Wayland/macOS, a Linux host tray, code signing and Magpie-style shader scaling remain deferred.
