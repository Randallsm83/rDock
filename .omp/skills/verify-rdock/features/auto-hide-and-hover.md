# Auto-hide, hover and running indicators

With `auto_hide = true` the dock parks off-screen below the bottom edge and slides up when the cursor rests on the bottom edge for `auto_show_delay_ms`. It slides away `auto_hide_delay_ms` after the cursor leaves. Hovering an icon magnifies it and its neighbours and shows a tooltip with the item name. A dot under an icon shows that its program is running.

## Sub-features

- `autohide-reveal` slides the dock up after the cursor sits on the bottom 2 px of the screen.
- `autohide-hide` slides the dock away after the cursor leaves the dock.
- `hover-magnify` scales icons near the cursor up to `magnification`.
- `hover-tooltip` shows the item name in an `RDockTooltip` window above the hovered icon.
- `running-indicator` draws a dot in `indicator_color` under items whose exe is running, refreshed on a timer.
- `fullscreen-hide` keeps the dock hidden while a fullscreen app is active when `hide_in_fullscreen = true`.

## How to get to it (user POV)

- Move the mouse to the bottom edge of the primary monitor and wait.
- Move the mouse across the icons.
- Start a program that has a dock item and look under its icon.

## Driving it with rdock-hal9k.sh

Preconditions:

- `rdock-hal9k.sh doctor` reports `console_usable: true`, a `built_exe`, and `desktop_lease: free`.
- These recipes are not scripted in `rdock-console.ps1`. Until they are, report them as unverified.

- **autohide-reveal.** Reveal and hide follow the global cursor from `GetCursorPos`, so posted messages cannot trigger them. A script would need real cursor movement with `SetCursorPos` or `SendInput` in the console session. That moves the user's pointer, so get the user's approval first. Then set `auto_hide = true`, move the cursor to the bottom edge, and poll the `rDock` window's `y` until it equals `screen_height - client_h`.
- **hover-tooltip.** Post `WM_MOUSEMOVE` at an icon center and immediately enumerate the dock PID's windows for a visible `RDockTooltip` window. The tooltip can vanish before the check, because winit's mouse-leave tracking posts `WM_MOUSELEAVE` while the real cursor is elsewhere.
- **running-indicator.** Start the probe exe as a long-running process, for example `rdock-verify-probe.exe /k`, wait for the next process poll, and compare the dock screenshot pixels under item 0 for `indicator_color` `#f38ba8`. Stop that probe by PID afterwards.

## Gotchas

- The verification config sets `auto_hide = false` and `magnification = 1.0` so that other features have a fixed layout. Turn them back on only inside this feature's run.
- The user's own dock runs at the same bottom-center spot. Screenshots can show both docks, and the verification dock is created later and is `topmost`.
- While a fullscreen app is active with `hide_in_fullscreen = true`, the dock never reveals. Check the user's foreground window before blaming auto-hide.
