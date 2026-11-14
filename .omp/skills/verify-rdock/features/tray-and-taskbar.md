# Tray icon and taskbar replacement

rDock adds a notification-area icon whose menu has `Quit rDock`, and left-clicking that icon shows the dock at the cursor. With `hide_windows_taskbar = true` it hides the Windows taskbar while running, re-hides it when Windows brings it back, and restores it when the dock exits cleanly. The `system_tray` special item opens the hidden tray icons overflow.

## Sub-features

- `tray-quit` exits the dock from the tray icon's `Quit rDock` menu item.
- `tray-show-dock` shows the dock at the cursor when the tray icon is left-clicked.
- `taskbar-hide` hides `Shell_TrayWnd` at startup and keeps it hidden.
- `taskbar-restore` shows the taskbar again when the dock exits through `Quit`, `Quit rDock`, or `WM_CLOSE`.
- `tray-overflow` opens the hidden tray icons from a `special = "system_tray"` item.

## How to get to it (user POV)

- Right-click or left-click the rDock icon in the notification area.
- Start rDock with the default config, which sets `hide_windows_taskbar = true`.

## Driving it with rdock-hal9k.sh

Preconditions:

- `rdock-hal9k.sh doctor` reports `console_usable: true`, a `built_exe`, and `desktop_lease: free`.
- These recipes are not scripted in `rdock-console.ps1`. Until they are, report them as unverified.

- **taskbar-hide / taskbar-restore.** Run these only when the user's own rDock is not running, because that instance already owns the taskbar state. Set `hide_windows_taskbar = true`, launch, and assert that `IsWindowVisible(FindWindow("Shell_TrayWnd"))` becomes false. Then post `WM_CLOSE` to the `rDock` window and assert that it becomes true again after the PID exits. Restore the taskbar with `ShowWindow(SW_SHOW)` on `Shell_TrayWnd` if the assertion fails.
- **tray-quit.** The tray icon lives in Explorer's XAML notification area, which exposes no Win32 child windows. Drive it through UI Automation: find the button whose name contains `rDock` under the taskbar's notification area (or the overflow after `Win+B`, Enter), invoke its context menu, and invoke `Quit rDock`. Assert that the dock PID exits by itself. This needs keyboard focus in the user's session, so get the user's approval first.

## Gotchas

- A forced kill (`Stop-Process`) skips the `exiting` handler and leaves the taskbar hidden when `hide_windows_taskbar = true`. The verification config keeps it `false`, and the console script closes the dock with `WM_CLOSE` before falling back to a kill by PID.
- After a forced kill, the tray icon can stay in the notification area until the pointer passes over it.
- Two rDock instances both hiding the taskbar fight over it. Only one instance should run with `hide_windows_taskbar = true`.
