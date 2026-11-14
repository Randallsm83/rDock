# rDock verification map

This directory is the maintained source for verifying the user-facing behavior of rDock, a Windows-only dock. Read the index before driving the app, then use the matching feature file as the recipe. All commands run from the Mac checkout root unless a step says otherwise.

## Baseline preconditions

- hal9k-win is reachable as `ssh hal9k-win`, ranmil is `Active` on `console` in `query user`, and the workstation is unlocked.
- The dock under test is `D:\rDock\target\x86_64-pc-windows-msvc\release\rdock.exe`, built by `.omp/skills/verify-rdock/scripts/rdock-hal9k.sh build` from this checkout.
- Every drive gets its own `HOME=%TEMP%\verify-rdock\runs\<run>\home`, so rDock reads and writes `<home>\.config\rdock\config.toml` there and never touches the user's `%USERPROFILE%\.config\rdock\config.toml`.
- The verification config sets `auto_hide = false`, `magnification = 1.0`, `hide_windows_taskbar = false`, and `hide_in_fullscreen = false`, with three items: `Verify Probe` (a copy of `cmd.exe` named `rdock-verify-probe.exe`), a separator, and the `This PC` special item.
- `rdock-hal9k.sh doctor` reports `console_usable: true`, `desktop_lease: free`, and the expected `windows_head`.
- The user's own rDock (`C:\Users\ranmil\.local\share\cargo\bin\rdock.exe`) keeps running. The run drives a second instance beside it and never stops or replaces the user's.

## Driving conventions

- Only `rdock-console.ps1`, started by the `verify-rdock-<run>` scheduled task, touches the desktop. Nothing over ssh shows a window, because ssh sessions run in session 0 with no desktop.
- Hold the shared desktop lease `%TEMP%\verify-desktop.lease` for the whole console drive. `rdock-remote.ps1 -Action drive` takes it and releases it.
- Find the dock by stable handles: the process ID recorded in `dock.json` and the visible top-level window titled `rDock` (winit class `Window Class`). The hover tooltip is a window of class `RDockTooltip`.
- Send input as posted client-coordinate mouse messages (`WM_MOUSEMOVE` 0x0200, `WM_LBUTTONDOWN` 0x0201, `WM_LBUTTONUP` 0x0202) to the dock HWND. The user's real cursor never moves.
- Compute click points from the config with the `Expect` function in `rdock-console.ps1`, which mirrors `Renderer::new` and `hit_test`. Do not hard-code screen coordinates.
- Never click a special item or an item that opens a window in the user's session unless the feature under test needs it, and close what it opened.

## Proof and skip reporting

- Each run writes `done.json` (named checks with pass/fail and details), `console.log`, `process.json`, `config-final.toml`, `rdock.out`/`rdock.err`, and PNG screenshots to `%TEMP%\verify-rdock\runs\<run>\`. `rdock-hal9k.sh prove` copies that folder to `${XDG_STATE_HOME:-~/.local/state}/verify-rdock/runs/<run>/` on the Mac.
- A side effect is proof only when it is observed outside the dock, for example a file the launched program wrote or the window size after a config edit.
- `screen-pre.png` must not be black (`lit_fraction > 0.02`). A black or locked screen is a blocker that needs the user, not a failed feature.
- Report a feature whose drive is not scripted in `rdock-console.ps1` as unverified, and name the missing step. Do not count a different path as proof.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order: `Sub-features`, `How to get to it (user POV)`, `Driving it with rdock-hal9k.sh`, and `Gotchas`.

## Features

- [Launch dock items](./launch-items.md) covers clicking app and special items, launch arguments, and focusing an already-open window. Scripted: `launch-click`.
- [Config file and hot reload](./config-hot-reload.md) covers first-run default config, editing `config.toml`, and live resize without restart. Scripted: `hot-reload`.
- [Auto-hide, hover and running indicators](./auto-hide-and-hover.md) covers reveal at the bottom edge, magnification, tooltips, and running-app dots. Not scripted.
- [Context menu and item editor](./context-menu.md) covers right-click actions: add, edit, remove, lock, save/load/reset config, and quit. Not scripted.
- [Tray icon and taskbar replacement](./tray-and-taskbar.md) covers the tray icon, `Quit rDock`, hiding the Windows taskbar, and the hidden-tray-icons special item. Not scripted.
