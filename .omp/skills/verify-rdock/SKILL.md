---
name: verify-rdock
description: "Drive the real rDock Windows dock (GUI) on hal9k-win from the Mac and capture proof: build the checkout there, launch a second isolated dock in the logged-on console session, click an icon or hot-reload config, and collect screenshots, window/process state and side effects. Use when you need evidence that a change to rDock works for a user, or when the dock misbehaves and you want a scripted repro."
---

# verify-rdock

rDock is a Windows-only GUI app (winit + softbuffer + windows-rs). It does not compile on macOS. This skill drives it on `hal9k-win` from the Mac checkout:

- `ssh hal9k-win` lands in session 0, which has no desktop. Builds, the doctor, and cleanup run there.
- The GUI drive runs inside ranmil's logged-on console session through a temporary interactive scheduled task named `verify-rdock-<run>`. The task runs `scripts/rdock-console.ps1`.
- The dock under test is a second instance with its own `HOME`. The user's own dock (`C:\Users\ranmil\.local\share\cargo\bin\rdock.exe`, started at logon) keeps running and is never stopped or replaced. rDock has no single-instance guard, so the two run side by side.

Proved end to end on 2026-11-13 against commit `113aa2aec599f84996450f464440c610d468b699` (origin/main, 2026-06-14). The Mac checkout and the Windows checkout `D:\rDock` were both at that HEAD. `D:\rDock` also has uncommitted edits in `src/main.rs`, which this skill does not build: it builds the Mac checkout's files, staged to `%TEMP%`. The proof runs were `prove all` (click plus hot reload, all 9 checks passing), `prove launch-click`, and a forced timeout (`RDOCK_DRIVE_TIMEOUT=15 RDOCK_HOLD_SECONDS=120`), which exited 2 after stopping its helper and dock, deleting the task, and releasing the lease. Each was followed by `cleanup`.

All helpers live in `scripts/`. Run them from the Mac checkout root. Set `RDOCK_LEASE_OWNER` to your agent name.

## Launch

1. Build: `.omp/skills/verify-rdock/scripts/rdock-hal9k.sh build`
   - This stages this checkout's `Cargo.toml`, `Cargo.lock`, `src/`, `bench/` and the helper scripts to `%TEMP%\verify-rdock\stage\`. It records `mac_head` and any uncommitted source in `stage\build-info.txt`.
   - Over ssh it runs `cargo build --release --locked --target x86_64-pc-windows-msvc` with `CARGO_TARGET_DIR=D:\rDock\target`. That is the checkout's own `target\`, and the triple subdirectory leaves the user's `target\release\rdock.exe` alone.
   - Ready when it prints `built D:\rDock\target\x86_64-pc-windows-msvc\release\rdock.exe ... sha256=...`. A warm build takes about 45 s.
   - The rustup proxy in `scoop\...\.cargo\bin` fails from ssh with "The system cannot execute the specified program". The helper calls the `stable-x86_64-pc-windows-msvc` toolchain's `cargo.exe` directly.
2. Launch and drive happen together in one console run: `RDOCK_LEASE_OWNER=<agent> .omp/skills/verify-rdock/scripts/rdock-hal9k.sh prove <launch-click|hot-reload|all>`
   - The helper takes the shared desktop lease, writes `runs\<run>\params.json`, creates and runs the `verify-rdock-<run>` task, and waits up to `RDOCK_DRIVE_TIMEOUT` seconds (default 180) for `done.json`.
   - On every exit path (pass, fail, or timeout) it stops the run in a fixed order. It runs `schtasks /end` first, then stops the console helper and every dock of the run, and confirms they have all exited. Only after that does it delete the task and release the lease.
   - A process counts as the run's own only if its PID and start time match `helper.json` or `dock.json`, which the console script records, or if it is a process of our exe started after the helper. If exit cannot be confirmed within 15 s, it keeps the lease and the task, prints `KEEPING LEASE`, and exits 3. A timeout exits 2, and failed checks exit 1.
   - The console script writes the verification config to `%TEMP%\verify-rdock\runs\<run>\home\.config\rdock\config.toml` and starts `rdock.exe` with `HOME` set to that folder and `RUST_LOG=info`.
   - Ready means a visible top-level window titled `rDock`, owned by the dock PID, at the expected client size (`187x85` at `icon_size = 48`), and holding its position for two polls. The check is `dock window ready` in `done.json`.
3. Teardown is part of every drive: `WM_CLOSE` to the dock window (a clean exit that removes its tray icon), then `Stop-Process -Id <pid>` if it is still alive after 5 s.

## Doctor

Run `.omp/skills/verify-rdock/scripts/rdock-hal9k.sh doctor` first, and again whenever anything looks off. It is read-only apart from copying the two `.ps1` helpers to `%TEMP%\verify-rdock\stage\scripts\`. Drive only when all of these hold:

- `console_usable: true`, meaning `query user` shows ranmil `Active` on `console` and no `LogonUI` runs in that session. A locked workstation renders black screenshots and needs the user to unlock it. Report that as a blocker.
- `desktop_lease` is `free` or names you. Other agents drive the same console. `prove` waits up to 30 minutes for the lease (it retries every 60 s). The lease is stale only if it is older than 45 minutes and no `verify-*` task and no other verify process is alive.
- `built_exe` exists, and `staged_source.mac_head` equals the commit you mean to test (`mac_source_dirty` lists any uncommitted source that was built in).
- `our_live_procs` is empty, and `leftover_tasks` is empty. If not, run cleanup.
- `user_rdock` lists the user's dock. Leave it alone.

## Drive

`scripts/rdock-console.ps1` drives the dock with Win32 window messages in the console session, using stable handles:

- The dock window is found by PID (from `dock.json`) plus title `rDock` (winit class `Window Class`). The hover tooltip window has class `RDockTooltip`.
- Input is posted client-coordinate mouse messages to that HWND (`WM_MOUSEMOVE` 0x0200, `WM_LBUTTONDOWN` 0x0201, `WM_LBUTTONUP` 0x0202). The user's real cursor never moves and focus is not stolen.
- Click points come from `Expect`, which mirrors `Renderer::new` and `Renderer::hit_test` for the verification config: padding `[0, 12]`, spacing 12, and items `Verify Probe`, separator, `This PC`. Item 0's center is `(49, 36)` at `icon_size = 48`.
- The verification config pins `auto_hide = false`, `magnification = 1.0`, `hide_windows_taskbar = false` and `hide_in_fullscreen = false`. The dock then stays put, click points stay valid, and the user's taskbar is never touched.

Scripted features (see `features/`):

- `launch-click`: click item 0, `Verify Probe`. Its exe is `%TEMP%\verify-rdock\bin\rdock-verify-probe.exe`, a renamed copy of `cmd.exe`, run with `args = ['/c', 'echo', 'rdock-click-<run>>', '<run>\clicked.txt']`. The check passes when `clicked.txt` reads `rdock-click-<run>`.
- `hot-reload`: rewrite the config with `icon_size = 64`. The check passes when the same PID's window becomes `241x104`.
- `all`: both, in that order.

Unscripted features (auto-hide, hover, context menu, tray, taskbar hiding) have recipes and traps in their feature files. Report them as unverified until a run covers them.

## Evidence

- Each run writes to `%TEMP%\verify-rdock\runs\<run>\` on hal9k-win. `prove` copies that folder to `${XDG_STATE_HOME:-$HOME/.local/state}/verify-rdock/runs/<run>/` on the Mac, and that copy survives cleanup.
- `done.json` holds named checks with `pass` and details: unlocked console, non-black screen, isolated config, ready window, the feature check, same process, our dock stopped, and user dock untouched. It also holds the exe path and sha256, the screenshot list with `lit_fraction`, and the process state.
- `screen-pre.png`, `dock-before.png`, `dock-after.png` and `screen-after.png` are physical-pixel captures (the script is per-monitor DPI aware).
- `process.json` lists the dock PID, path, session, threads, handles, private MB, and every window of the PID with class, title, rect, client size, `topmost` and DPI.
- `clicked.txt` is the launch side effect. `config-final.toml` is the config the dock ended with. `rdock.out` and `rdock.err` hold the dock's stdio. `console.log` is the task transcript.
- Proof standards:
  - Use the real user path: a click on the icon, or an edit of the config file.
  - Capture the action and the resulting state: before and after screenshots plus window geometry.
  - Check the side effect outside the dock: the file the launched program wrote.
  - Nothing is mocked. The probe program is a real exe launched by rDock's own `launch_item`.

## Cleanup

`RDOCK_LEASE_OWNER=<agent> .omp/skills/verify-rdock/scripts/rdock-hal9k.sh cleanup` does the following:

- Handles every run folder under `%TEMP%\verify-rdock\runs\` and every `verify-rdock-*` task. For each one it runs `schtasks /end`, stops the run's helper and docks by PID (PID and start time must match), confirms they have exited, and then deletes the task.
- If any exit cannot be confirmed, it keeps the lease and `%TEMP%\verify-rdock\`, prints `KEEPING LEASE`, and exits 3. Report that.
- Removes the desktop lease if its first word is your owner name.
- Deletes `%TEMP%\verify-rdock\`, including the stage, the probe copy and the remote evidence.

It never stops the user's dock and never deletes the Mac evidence under `~/.local/state/verify-rdock/runs/`. The built exe stays in `D:\rDock\target\x86_64-pc-windows-msvc\release\` (gitignored build output) so the next build is incremental. Every config rDock wrote during a run lives under the run's own `HOME` inside `%TEMP%\verify-rdock`, so cleanup removes it, and the user's `%USERPROFILE%\.config\rdock\config.toml` is never read or written. Run cleanup after every failed attempt too.

## Helpers

- `scripts/rdock-hal9k.sh stage|build|doctor|prove [feature]|cleanup` is the Mac entry point (POSIX sh). Environment:
  - `RDOCK_HOST` (default `hal9k-win`)
  - `RDOCK_LEASE_OWNER` (default `verify-rdock`)
  - `RDOCK_LEASE_WAIT_MINUTES` (default 30; raise it when other agents queue for the console)
  - `RDOCK_DRIVE_TIMEOUT` (default 180 s)
  - `RDOCK_HOLD_SECONDS`: a test hook, default 0. The console helper stalls this long after the dock is ready. Combine it with a short `RDOCK_DRIVE_TIMEOUT` to prove the timeout stop path.
  - `XDG_STATE_HOME`
- `scripts/rdock-remote.ps1 -Action doctor|build|drive|cleanup` runs on hal9k-win over ssh. `rdock-hal9k.sh` invokes it as `pwsh -NoProfile -NonInteractive -ExecutionPolicy Bypass -File %TEMP%\verify-rdock\stage\scripts\rdock-remote.ps1 -Action ...`. Parameters: `-RunId`, `-Feature`, `-Checkout` (default `D:\rDock`), `-LeaseOwner`, `-LeaseWaitMinutes` (default 30), `-DriveTimeoutSeconds` (default 180), `-HoldSeconds` (default 0).
- `scripts/rdock-console.ps1 -RunId <id>` runs only inside the console session, started by the scheduled task. It reads `feature` and `checkout` from `runs\<id>\params.json`, which `rdock-remote.ps1` writes, because `schtasks /tr` is capped at 261 characters. Never run it over ssh, because it would find no desktop.
- To script another feature, add a branch to `rdock-console.ps1` next to `launch-click` and `hot-reload` that records `Check` results. Then add the name to the `-Feature` `ValidateSet` in `rdock-remote.ps1` and to the feature check at the top of `rdock-console.ps1`.

For keeping the feature map honest as the app changes, use `/maintain-verification-skill`.
