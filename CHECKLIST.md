# desktop-tools physical checklist

Only unresolved physical checks belong here. Unit tests, IPC probes, automated dialog tests and successful builds do not constitute physical acceptance.

**Safety:** gracefully exit the old suite before replacing `stage`. Do not force-kill a pre-breakaway host while its Job still contains user applications.

## Current acceptance

- [ ] Stage and run the host and all ten plugins from one release build. Record their executable paths, then repeat representative hotkey, dialog and lifecycle checks in hosted and standalone modes. IPC wire v3 does not support mixed old/new binaries.
- [ ] Launch WezTerm, Double Commander and two Start Up apps from the new host. Exercise plugin Disable/Restart, normal host Exit and a hard host kill in separate runs. User applications remain open; plugin-owned descendants are cleaned up each time.
- [ ] For both GoldenDict plugins with `idle_exit = true`, verify that a plugin-started main instance exits after `idle_exit_secs`, a valid query refreshes the deadline, and a pre-existing instance survives. Restore the preferred timeout afterwards.
- [ ] With the pointer over window A, focus window B through Win+Tab and Alt+Tab before GoldenDict binding. B is bound, not A. Taskbar, desktop, task view and shell surfaces bind nothing; a legitimate Explorer folder window still works.
- [ ] Focus A then B and press `swapWindows` once: their complete rectangles exchange without arming a selection. Press again to reverse the swap. Window Undo ignores the swaps, and taskbar/desktop/task view never become targets.
- [ ] Start Up with two disposable apps: a held hotkey starts exactly one instance of each and applies placement. A second batch leaves existing processes running, reapplies placement and starts only missing apps. An unsaved-changes prompt or process-inspection failure causes neither a duplicate nor a force-kill; repeated hotkeys during a batch do nothing.
- [ ] Rectangle places each matching new window once on the pointer's monitor, including a second main window. Existing windows, later manual moves and ordinary new tabs remain untouched. `desktop = "current"` does not follow later desktop switches. Record any dragged-out tab that generic Win32 cannot distinguish from a new top-level window.
- [ ] Fully exit Sublime Text and launch its configured executable directly. Its new window moves once to the currently viewed desktop even when Sublime would reopen on its last-used desktop.
- [ ] App Toggle accepts typing immediately after a cold WezTerm launch, after restoring a minimized target and after returning to the previous application. Using only the portable ZIP, also verify launch/focus through a PATH shim and an absolute path to another portable executable.
- [ ] Quick Switch automatic and manual navigation work in real native Open and Save As dialogs. The complete directory is read back, the actual folder/address field changes, and the original suggested file name is restored without opening or saving a file. Test spaces, Unicode and focus changes; record each application. Do not claim custom or inaccessible dialogs.
- [ ] A fresh portable profile has no App Toggle bindings, application-specific Rectangle rules or Key Map replacements. The real user profile retains its previous effective values solely in user patches, including `#alpha`, `#Alpha`, `#->`, `>>star` and `;em`; compare behavior before and after migration.
- [ ] Set a personal Key Map trigger such as `#en` to `false`, save, and confirm automatic reload stops its replacement. Restore its text value, save, and confirm the replacement returns without Restart.
- [ ] On Win10, test personal `Win+Number` and reference `Win+Alt+Number` virtual-desktop bindings with Window started before and after Shell. No pinned app, Jump List or other Shell action may fire. Repeat ordinary Win+E and held/repeated keys.
- [ ] With Keyboard Switch's Swap ESC/CapsLock enabled, latch native CapsLock and Restart the plugin. CapsLock is cleared before normal input resumes, CapsLock sends one Esc, Esc switches layout, and repeated Restart leaves no uppercase state latched.

## Deferred by the user

- [ ] Create a Pin on each of two virtual desktops. Each appears only on its own desktop and retains its position and image; Pins add no taskbar or Alt+Tab entry, and drag, edge-resize, Esc/right-click still work.
- [ ] On multiple monitors/DPIs, confirm a Pin keeps its original geometry and appearance. Close a desktop containing a Pin and confirm it remains usable on the surviving desktop.

## Acceptance for planned follow-ups

- [ ] After the menu follow-up, verify that temporary Suspend is adjacent to persistent Disable/Restart/config/log actions, Window's root config entry is in the same block, and Keyboard group Suspend resumes every child without changing persistent Enable states or pre-existing individual Suspend states.
- [ ] After the Taskbar Pin full-screen follow-up, test full-screen video, a borderless full-screen app and an ordinary maximized window. Simulated sorting never moves/clicks inside a full-screen app, resumes after exit, and continues for an ordinary maximized window.
