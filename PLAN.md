# desktop-tools follow-up plan

This file tracks unresolved work only. Candidate implementations still require the physical gates in `CHECKLIST.md`; automated tests are not physical acceptance.

## P0 — acceptance and unresolved defects

- [ ] **GoldenDict group hotkeys:** confirm the personal bindings on Win11 and reproduce the Win10 failure with host logs. Win-modified steps may require the shared low-level-hook path rather than `RegisterHotKey`; do not rewrite registration without the failing combo and error.
- [x] **Start Up PATH executables:** physically verify bare `exe`/`command` names launch through PATH, existing same-name processes are not duplicated, and absolute paths still select one installation.
- [ ] **Automatic placement boundaries:** physically verify that owned Sublime dialogs stay untouched, second main windows still place, and cold-launched WezTerm remains on the pointer's secondary monitor after initialization. If WezTerm still returns to the primary monitor after Rectangle's single next-poll correction, capture placement errors and timing before adding more retries.
- [ ] **Win10 virtual-desktop hotkeys:** investigate why personal `Win+Number` and shipped `Win+Alt+Number` bindings fall through to Shell on Win10 while Win11 works. Check low-level-hook ordering/timeout and Shell Keys ownership before changing defaults; test both plugin start orders. No root-cause fix is claimed yet.
- [x] **Win11 taskbar icon loss:** distinguish blank icons from removed buttons with Taskbar Pin disabled/enabled and record Explorer restarts/profile. No icon cache or UIA write path is currently known; do not change drag code without a reproduction.

## P1 — default-policy review

- [ ] Audit partial-config failure behavior, then make separate safe-default decisions for forced US layout on focus change, the 66 Shell suppressions, automatic Taskbar centering/hiding and Locker's initial password. Do not hide these policy changes inside personal-example cleanup.

## P2 — new requests (design before implementation)

- [x] **Tray menu consistency:** place temporary `Suspend <plugin-id>` next to persistent Disable/Restart/config/log actions; use short `Suspend *-tools` wording. Move Window's host-owned root config action into that lifecycle/config block.
- [x] **Keyboard group Suspend:** add one temporary group-level action covering all keyboard child plugins. Preserve each child's prior suspend state and restore atomically; group Suspend must not become persistent Disable.
- [ ] **Taskbar Pin full-screen safety:** pause all simulated mouse sorting while a real full-screen/presentation/secure desktop is active, then resume on the next poll. Check again immediately before injecting input. Do not treat ordinary maximized windows as full-screen; exclude shell and desktop windows.

## Warnings and deferred checks

- Pin `Ctrl+C` writes image clipboard formats (`CF_DIB`/`CF_BITMAP`). Double Commander's file paste needs `CF_HDROP`; use the existing PNG save actions instead. Do not add temporary-file clipboard side effects without an explicit requirement.
- Portable App Toggle acceptance means a PATH shim plus an absolute path to another portable executable; it does not require a Setup installer.
- Gracefully exit the old suite before replacing `stage`. Do not force-kill a pre-breakaway host while its Job still contains user applications.
- The physical Pin-on-two-desktops check remains deferred by the user and unchecked in `CHECKLIST.md`.
