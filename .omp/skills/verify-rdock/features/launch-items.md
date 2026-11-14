# Launch dock items

Clicking an icon in the dock starts the program configured for that item with its `args`, or runs a built-in Windows function for a `special` item. If a window of a program with the same executable file name already exists, rDock brings that window forward instead of starting a second copy.

## Sub-features

- `launch-app` starts `path` with `args` when the item is clicked and released without dragging.
- `launch-focus-existing` focuses an existing top-level window whose process has the same exe file name, and starts nothing.
- `launch-special` runs a special item such as `this_pc`, `start_menu`, `settings`, or `run_dialog`.
- `launch-separator-inert` does nothing when a separator is clicked.

## How to get to it (user POV)

- Left-click an icon in the dock.
- Left-click the tray icon to show the dock at the cursor, then click an icon.

## Driving it with rdock-hal9k.sh

Preconditions:

- `rdock-hal9k.sh doctor` reports `console_usable: true`, a `built_exe`, and `desktop_lease: free`.
- The verification config's item 0 is `Verify Probe` with `path = '%TEMP%\verify-rdock\bin\rdock-verify-probe.exe'` and `args = ['/c', 'echo', 'rdock-click-<run>>', '<run dir>\clicked.txt']`.

- **launch-app.** Click item 0. Run `RDOCK_LEASE_OWNER=<your agent name> .omp/skills/verify-rdock/scripts/rdock-hal9k.sh prove launch-click`. The console script posts `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, and `WM_LBUTTONUP` at item 0's center (`49,36` for `icon_size = 48`). `done.json` has the check `click launched item 0 (probe wrote clicked.txt)` with `pass: true`, and `clicked.txt` in the evidence folder reads `rdock-click-<run>`.
- **Proof.** `dock-before.png` and `dock-after.png` show the three-item dock, and `process.json` shows the `rDock` window with `topmost: true` and the expected client size (`187x85` at `icon_size = 48`).
- **launch-focus-existing.** Not scripted. To add it, open a window of a program with a unique exe name before the click, then assert that no new process with that name starts and that its window becomes the foreground window.
- **launch-special.** Not scripted, because every special item opens a shell window in the user's session. To add it, click item 2 (`This PC`, center x = item 0 center + 48 + 12 + 16 + 12), wait for a new `CabinetWClass` window, capture it, and close only that HWND.

## Gotchas

- rDock matches existing windows by exe file name only. A probe named `cmd.exe` would focus any console window the user has open, which is why the probe is a renamed copy.
- Hit testing uses the current magnified icon widths. The verification config sets `magnification = 1.0` so the click point stays where `Expect` computes it. With magnification the icons shift while the cursor moves.
- A press that moves more than 5 px before release becomes a drag when `locked = false`, and the release reorders items and saves the config instead of launching.
- Posted messages reach the dock only while it is running in the console session. From an ssh session the window never exists, because ssh runs in session 0.
