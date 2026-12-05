# rDock Stability Fixes

## Click selection fix (2026-10-10)

Left press now queries the current cursor position, converts it to dock-local
coordinates, and hit-tests the rendered icons instead of trusting cached hover
state. Blank presses and failed cursor queries clear any stale click selection.
The release/drag behavior is unchanged, including separator non-launch and
unlocked reordering. Release build passed; source-extracted regression checks
failed on the old handler and passed on the new handler. These checks do not
prove physical mouse delivery or Windows-wide missed-click resolution.

> **Status note (2026-07-28).** Parts of this document describe a design that has
> since been replaced. Read this section before acting on anything below.
>
> - **Hidden dock is parked fully off-screen**, not left with a 5 px sliver.
>   `dock_y_hidden = screen_height + 20`, and reveal is driven by *cursor
>   polling* (`check_mouse_position`) rather than by window enter/leave events.
>   The "increase hidden visibility to 5 px" item under Issue 1 no longer
>   reflects the code.
> - **`set_visible(true)` calls were removed deliberately**, not lost. `cf10409`
>   dropped the per-frame call from the animation loop as spurious, and
>   `7899899` dropped it from `show_dock()` to eliminate DWM recomposition flash
>   on the transparent window. Do not "restore" them: re-adding the unguarded
>   call makes the dock advance ~1 px per reveal instead of sliding.
> - **Timers and animation are stepped from `about_to_wait`.** Because a hidden
>   dock sits entirely outside the desktop, Windows may deliver it no paint at
>   all. While `check_show()` and `update_animations()` ran only from
>   `RedrawRequested`, a matured `show_timer` could set
>   `dock_y_target = dock_y_visible` while `dock_y_current` stayed hidden; the
>   show trigger then refused to start a new timer (it requires
>   `dock_y_target != dock_y_visible`), latching the dock hidden until something
>   forced a repaint. Measured 3/10 reveals before, 12/12 after moving both the
>   timer consumption and the animation step into `about_to_wait`.
>   `redraw()` remains paint-driven, and stepping was removed from
>   `RedrawRequested` so no frame advances twice.
> - Panics are mirrored to `~/.config/rdock/panic.log`, since
>   `windows_subsystem = "windows"` leaves the process with no stderr and a Rust
>   panic raises no Windows Event Log entry.

## Issues Fixed

### 1. Dock Disappearing Randomly
**Problem**: The dock would disappear and not come back even when cursor moved to bottom of screen.

**Fixes**:
- Increased hidden state visibility from 2px to 5px for more reliable cursor detection
- Added window visibility enforcement in `show_dock()` to ensure window is always visible
- Added visibility check during animations to prevent window from being hidden mid-animation
- Fixed race condition in `CursorLeft` event that could trigger hide timer even when dock was already hidden
- Added better state tracking to prevent the dock from getting "stuck" in hidden state

### 2. Windows Taskbar Not Staying Hidden
**Problem**: Windows taskbar would randomly reappear, especially after focus changes or system events.

**Fixes**:
- Added `TASKBAR_CHECK_INTERVAL` (1 second) to periodically re-hide the taskbar
- Implemented `check_taskbar_visibility()` that runs every second to aggressively re-hide taskbar
- Enhanced `set_taskbar_visibility()` to:
  - Use more aggressive hiding by moving taskbar off-screen (`SetWindowPos`)
  - Find ALL secondary taskbars on multi-monitor setups using `FindWindowExW` in a loop
  - Apply both `SW_HIDE` and position offset for maximum effectiveness

## Technical Changes

### New Constants
```rust
const TASKBAR_CHECK_INTERVAL: Duration = Duration::from_secs(1);
```

### New Fields
```rust
last_taskbar_check: Instant,  // Track when we last checked taskbar
```

### Modified Functions

1. **`set_taskbar_visibility()`**
   - Now moves taskbar windows to position (-10000, -10000) in addition to hiding
   - Properly enumerates all secondary taskbars in multi-monitor setups

2. **`check_taskbar_visibility()`** (NEW)
   - Called every redraw
   - Re-hides taskbar every second if configured
   - Ensures taskbar stays hidden even if Windows restores it

3. **`show_dock()`**
   - Now calls `window.set_visible(true)` and `window.focus_window()`
   - Ensures dock stays on top and visible

4. **`update_animations()`**
   - Added `window.set_visible(true)` during position updates
   - Prevents window from disappearing during animation

5. **`CursorLeft` handler**
   - Only starts hide timer if dock is actually visible
   - Prevents race conditions that could hide dock prematurely

## Testing

To test the fixes:

1. **Dock Visibility**:
   - Move cursor to bottom of screen → dock should appear
   - Move cursor away → dock should hide after delay
   - Move cursor back quickly → dock should reappear reliably

2. **Taskbar Hiding**:
   - Launch rdock with `hide_windows_taskbar = true`
   - Switch between windows, open menus, etc.
   - Taskbar should stay hidden (checked every 1 second)

## Building

```powershell
# Stop rdock if running
# Then build:
cargo build --release
```

## Configuration

No config changes needed. The fixes work with existing `config.toml`:

```toml
[dock]
auto_hide = true                # Dock auto-hide behavior
hide_windows_taskbar = true     # Hide Windows taskbar
```

## Future Improvements

If issues persist, consider:
- Reduce `TASKBAR_CHECK_INTERVAL` to check more frequently
- Increase hidden dock visibility beyond 5px
- Add debug logging to track dock state transitions
- Implement Windows message hook to detect taskbar restore events
