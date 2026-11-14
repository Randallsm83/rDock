# Context menu and item editor

Right-clicking the dock opens a native popup menu. When icons are unlocked, it can add an app, a separator, or a special item, and it can edit or remove the clicked item. In every state it can toggle the lock, open, save, load, or reset the config, and quit. Item-specific entries appear for running apps (`Quit <name>`) and the Recycle Bin (`Empty Recycle Bin`).

## Sub-features

- `menu-lock-toggle` switches between `Unlock Icons` and `Lock Icons` for this session only (not saved).
- `menu-add-item` opens the item editor (`Add Item...`) and appends the new item, saving the config.
- `menu-add-separator` appends a separator (`Add Separator`) and saves.
- `menu-add-special` picks from the `Add Special Item` submenu and opens the editor prefilled.
- `menu-edit-remove` changes the clicked item (`Edit Item...`) or removes it (`Remove`).
- `menu-config-files` covers `Edit Config...`, `Save Config As...`, `Load Config...`, `Reset Settings`, and `Reset All`.
- `menu-quit` exits rDock (`Quit`). `Quit <name>` closes a running app, and `Empty Recycle Bin` empties the bin.

## How to get to it (user POV)

- Right-click an icon for the item entries plus the general entries.
- Right-click empty dock space for the general entries only.

## Driving it with rdock-hal9k.sh

Preconditions:

- `rdock-hal9k.sh doctor` reports `console_usable: true`, a `built_exe`, and `desktop_lease: free`.
- These recipes are not scripted in `rdock-console.ps1`. Until they are, report them as unverified.

- **Open the menu.** Post `WM_MOUSEMOVE` and then `WM_RBUTTONDOWN` (0x0204) and `WM_RBUTTONUP` (0x0205) at the target point. rDock calls `TrackPopupMenu` with `TPM_RETURNCMD`, which blocks the dock thread until the menu closes. While it is open, a top-level window of class `#32768` owned by the dock PID exists.
- **Pick an entry.** Send keys to the open menu with `SendInput` (arrow keys and Enter, or the underlined accelerators). `SendInput` types into whatever the user has focused, so get the user's approval first. A posted `WM_KEYDOWN` does not reach a modal menu loop reliably.
- **menu-add-separator.** With `locked = false`, choose `Add Separator`. Assert that `config.toml` gains `separator = true` and the dock width grows by one icon slot plus spacing.
- **menu-quit.** Choose `Quit`. Assert that the dock PID exits by itself within 5 s.

## Gotchas

- With `locked = true` (the default template and the verification config), the add, edit, and remove entries are hidden. `Lock Icons`/`Unlock Icons` does not persist; edit `locked` in the config to change the starting state.
- `Edit Config...` runs `cmd /c start "" <config>`, which opens an editor window in the user's session. Close only that window.
- `Save Config As...` and `Load Config...` open modal common file dialogs that block the dock until dismissed.
- `Reset All` overwrites the config with the default template, which sets `hide_windows_taskbar = true` and hides the user's taskbar until the dock exits cleanly.
- `Empty Recycle Bin` empties the user's real Recycle Bin. Never choose it in a verification run.
