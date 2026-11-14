# Config file and hot reload

rDock keeps its settings and items in `%HOME%\.config\rdock\config.toml` (falling back to `%USERPROFILE%`). On first start with no file it writes a commented default config. When the file changes, the running dock reloads it within about half a second and resizes and repositions itself without a restart.

## Sub-features

- `config-first-run` writes the default template (Start Menu, Recycle Bin, This PC, User Folder, a separator, and more) when no config exists.
- `config-reload-resize` applies a changed `icon_size`, `spacing`, `padding`, or item list to the running dock.
- `config-reload-invalid` keeps the current dock when the edited file fails to parse.
- `config-startup-invalid` exits at startup with an error when the existing config fails to parse.

## How to get to it (user POV)

- Edit `config.toml` in any editor and save.
- Right-click the dock and choose `Edit Config...`, which opens the file with its default program.
- Choose `Reset All` from the right-click menu, which rewrites the default template and triggers a reload.

## Driving it with rdock-hal9k.sh

Preconditions:

- `rdock-hal9k.sh doctor` reports `console_usable: true`, a `built_exe`, and `desktop_lease: free`.
- The verification config starts at `icon_size = 48` with three items, so the dock client area is `187x85`.

- **config-reload-resize.** Change `icon_size` from 48 to 64 in the running dock's config. Run `RDOCK_LEASE_OWNER=<your agent name> .omp/skills/verify-rdock/scripts/rdock-hal9k.sh prove hot-reload`. The console script rewrites `<run>\home\.config\rdock\config.toml`. `done.json` has `hot reload resized dock (icon_size 48 -> 64)` with `pass: true` and a client size of `241x104`, and `same process after reload` names the unchanged PID.
- **Proof.** `dock-before.png` shows the 48 px dock, `dock-after.png` shows the 64 px dock, and `config-final.toml` holds `icon_size = 64`.
- **config-first-run.** Not scripted. To add it, launch with an empty `HOME` directory instead of calling `WriteConfig`, then assert that `config.toml` appears with the `rDock Configuration` banner and that the dock shows its default items. The default template sets `hide_windows_taskbar = true`, so stopping that instance must go through `WM_CLOSE` (which restores the taskbar), never a forced kill.
- **config-reload-invalid.** Not scripted. To add it, write a file with a TOML syntax error and assert that the window size and PID stay unchanged.

## Gotchas

- The `HOME` variable wins over `USERPROFILE`. A run without its own `HOME` reads and rewrites the user's real config.
- The reload watcher polls the file's modification time every 500 ms and also uses `notify`. Wait for the expected window size, not a fixed sleep.
- `padding = [0, 12]` means horizontal 0 and vertical 12. The width formula counts a separator as a full icon slot, while hit testing counts it as `icon_size / 3`.
