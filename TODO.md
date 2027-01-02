# desktop-tools TODO

Open work and unconfirmed physical checks only. Remove an item once it is verified; completed items and build logs are not kept here. Operating rules live in `AGENTS.md`, and architecture or deferred technical-debt boundaries live in `MERGE.md`. Unit tests and IPC probes do not sign off a physical gate.

## Unverified physical acceptance

- [ ] **GoldenDict group hotkeys (Win10 and Win11):** after pressing a personal `goldendict-search-in-group` binding, including multi-step sequences, confirm each lookup searches its own configured group rather than `default`. Current profile: `alt+shift+z` -> `default`, `alt+shift+x` -> `translate`, `alt+x > alt+x` -> `grammar`, popup mode on. The fix passes both `--group-name` and `--popup-group-name` via `kit::goldendict::search_args`. If a chord still does not fire, record host/plugin logs and whether it contains Win.
- [ ] **Win11 occasional taskbar icon loss:** reproduce with Windows taskbar pinning enabled and disabled. Distinguish a blank icon on an existing button from a removed/unpinned button, and record Explorer restarts and the active Taskbar profile. Do not change centering/UIA code without a reproduction.
- [ ] **Win11 virtual-desktop persistence:** after the virtual-desktop persistence follow-up, create multiple virtual desktops, restart Windows, and confirm that they are restored.

## Policy and follow-up decisions

- [ ] **Default-policy review:** audit partial-config failure behavior, then make separate safe-default decisions for forced US layout on focus change, the 66 Shell suppressions, automatic Taskbar centering/hiding and Locker's initial password. Do not hide policy changes inside example cleanup.
