# desktop-tools follow-up plan

This file tracks unresolved work only. Candidate implementations still require the physical gates in `CHECKLIST.md`; automated tests are not physical acceptance.

## P0 — acceptance and unresolved defects

- [ ] **External process lifetime:** physically verify per-plugin kill-on-close Jobs and Window application breakaway. Host/plugin Exit, Disable and Restart must clean up plugin-owned descendants without closing WezTerm, Double Commander, Sublime or other user applications.
- [ ] **GoldenDict idle lifetime:** physically verify both plugins. Only the plugin-started main instance may exit; a pre-existing instance must survive, valid queries refresh the deadline, and forwarding children or temporary process-query errors must not discard ownership.
- [ ] **GoldenDict binding target:** physically verify foreground-only binding through mouse, Alt+Tab, Win+Tab and taskbar focus changes. Taskbars, desktop, task view/switcher, shell flyouts, cloaked/tool/no-activate windows and desktop-tools-owned windows remain ineligible.
- [ ] **Start Up idempotence:** physically verify that existing apps are placed rather than closed/restarted, later batches start only missing apps, repeated hotkeys during a batch do nothing, and unsaved-changes or inspection failures cause neither duplicates nor force-kills.
- [ ] **Current-monitor placement:** physically verify automatic Rectangle/Start Up placement on the pointer's monitor. Ordinary interactive Rectangle actions remain relative to their own window.
- [ ] **swapWindows:** physically verify one-hotkey MRU exchange and reverse exchange, with no global Undo entries and no shell/invalid targets.
- [ ] **Quick Switch:** physically verify automatic and manual navigation in real native Open/Save dialogs. The actual folder changes and the original file name is restored without opening or saving a file. Record each tested application.
- [ ] **App Toggle keyboard focus:** physically verify immediate typing after cold-launching or restoring WezTerm and after returning to the previous application.
- [ ] **Win10 virtual-desktop hotkeys:** investigate why personal `Win+Number` and shipped `Win+Alt+Number` bindings fall through to Shell on Win10 while Win11 works. Check low-level-hook ordering/timeout and Shell Keys ownership before changing defaults; test both plugin start orders. No root-cause fix is claimed yet.
- [ ] **Key Map sparse-patch reload:** reproduce the reported need for Restart after setting a personal trigger to `false`. Saving the user patch should auto-reload; Restart is only a workaround. Reproduce with the actual user file before changing reload code.

## P1 — default-policy review

- [ ] Audit partial-config failure behavior, then make separate safe-default decisions for forced US layout on focus change, the 66 Shell suppressions, automatic Taskbar centering/hiding and Locker's initial password. Do not hide these policy changes inside personal-example cleanup.

## P2 — new requests (design before implementation)

- [ ] **Tray menu consistency:** place temporary `Suspend <plugin-id>` next to persistent Disable/Restart/config/log actions; use short `Suspend *-tools` wording. Move Window's host-owned root config action into that lifecycle/config block.
- [ ] **Keyboard group Suspend:** add one temporary group-level action covering all keyboard child plugins. Preserve each child's prior suspend state and restore atomically; group Suspend must not become persistent Disable.
- [ ] **Taskbar Pin full-screen safety:** pause all simulated mouse sorting while a real full-screen/presentation/secure desktop is active, then resume on the next poll. Check again immediately before injecting input. Do not treat ordinary maximized windows as full-screen; exclude shell and desktop windows.

## Warnings and deferred checks

- Pin `Ctrl+C` writes image clipboard formats (`CF_DIB`/`CF_BITMAP`). Double Commander's file paste needs `CF_HDROP`; use the existing PNG save actions instead. Do not add temporary-file clipboard side effects without an explicit requirement.
- Portable App Toggle acceptance means a PATH shim plus an absolute path to another portable executable; it does not require a Setup installer.
- Gracefully exit the old suite before replacing `stage`. Do not force-kill a pre-breakaway host while its Job still contains user applications.
- Physical Pin-on-two-desktops and multi-monitor/DPI Pin checks remain deferred by the user and unchecked in `CHECKLIST.md`.
