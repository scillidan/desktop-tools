# desktop-tools TODO

Open work and unconfirmed physical checks only. Remove an item once it is verified; completed items and build logs are not kept here. Operating rules live in `AGENTS.md`, and architecture or deferred technical-debt boundaries live in `MERGE.md`. Unit tests and IPC probes do not sign off a physical gate.

## Unverified physical acceptance

- [ ] **Win11 virtual-desktop persistence:** after the virtual-desktop persistence follow-up, create multiple virtual desktops, restart Windows, and confirm that they are restored.

## Policy and follow-up decisions

- [ ] **Default-policy review:** audit partial-config failure behavior, then make separate safe-default decisions for forced US layout on focus change, the 66 Shell suppressions, automatic Taskbar centering/hiding and Locker's initial password. Do not hide policy changes inside example cleanup.
