#![windows_subsystem = "windows"]

mod app_monitor;
mod config;
mod context_menu;
mod item_editor;
mod renderer;
mod tooltip;
mod tray_popup;
mod window_focus;

use anyhow::Result;
use config::{Config, DockItem, DockSettings};
use notify::{Watcher, RecursiveMode, Event, EventKind};
use renderer::Renderer;
use tooltip::Tooltip;
use softbuffer::Surface;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    TrayIconBuilder, TrayIconEvent,
};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId, WindowLevel};

const PROCESS_CHECK_INTERVAL: Duration = Duration::from_secs(5);
const ANIMATION_FRAME_TIME: Duration = Duration::from_millis(16);
const TASKBAR_CHECK_INTERVAL: Duration = Duration::from_secs(1);
const MOUSE_POLL_INTERVAL: Duration = Duration::from_millis(50);
const FULLSCREEN_CHECK_INTERVAL: Duration = Duration::from_millis(500);
const ZORDER_REASSERT_INTERVAL: Duration = Duration::from_millis(1000);


/// Check if a fullscreen application is currently running
#[cfg(windows)]
fn is_fullscreen_app_active() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
    
    unsafe {
        // Get the foreground window
        let fg_hwnd = GetForegroundWindow();
        if fg_hwnd.0.is_null() {
            return false;
        }
        
        // Skip desktop and shell windows
        let desktop = GetDesktopWindow();
        let shell = GetShellWindow();
        if fg_hwnd == desktop || fg_hwnd == shell {
            return false;
        }
        
        // Skip our own dock window and common shell windows
        let mut class_name = [0u16; 256];
        let len = GetClassNameW(fg_hwnd, &mut class_name);
        if len > 0 {
            let class = String::from_utf16_lossy(&class_name[..len as usize]);
            // Skip Windows shell components
            if class.contains("Shell_") || class.contains("Progman") || class == "WorkerW" {
                return false;
            }
        }
        
        // Get window rect
        let mut window_rect = RECT::default();
        if GetWindowRect(fg_hwnd, &mut window_rect).is_err() {
            return false;
        }
        
        // Get monitor info for the window's monitor
        let monitor = MonitorFromWindow(fg_hwnd, MONITOR_DEFAULTTOPRIMARY);
        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
            return false;
        }
        
        let screen_rect = monitor_info.rcMonitor;
        let screen_w = (screen_rect.right - screen_rect.left) as f32;
        let screen_h = (screen_rect.bottom - screen_rect.top) as f32;
        
        // Calculate how much of the screen the window covers
        let win_w = (window_rect.right - window_rect.left) as f32;
        let win_h = (window_rect.bottom - window_rect.top) as f32;
        let coverage = (win_w * win_h) / (screen_w * screen_h);
        
        // Check window styles to distinguish fullscreen from maximized
        let style = GetWindowLongW(fg_hwnd, GWL_STYLE) as u32;
        let has_caption = (style & WS_CAPTION.0) != 0;
        let has_thickframe = (style & WS_THICKFRAME.0) != 0;
        let is_decorated = has_caption || has_thickframe;
        
        // Check if window is at/near screen edges (allows for slight offsets)
        let tolerance = 20;
        let near_edges = 
            window_rect.left <= screen_rect.left + tolerance &&
            window_rect.top <= screen_rect.top + tolerance &&
            window_rect.right >= screen_rect.right - tolerance &&
            window_rect.bottom >= screen_rect.bottom - tolerance;
        
        // Consider fullscreen if:
        // 1. Window covers 99%+ of screen AND has no decorations (true/borderless fullscreen)
        //    Maximized windows have WS_CAPTION/WS_THICKFRAME and should NOT trigger this.
        if coverage >= 0.99 && !is_decorated {
            return true;
        }
        
        // 2. Window covers 95%+ and is near all edges, without decorations (borderless windowed)
        if coverage >= 0.95 && near_edges && !is_decorated {
            return true;
        }
        
        // 3. Covers 90%+ with no decorations - probably a game
        coverage >= 0.90 && !is_decorated
    }
}

/// Hide or show the Windows taskbar
#[cfg(windows)]
fn set_taskbar_visibility(visible: bool) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    
    unsafe {
        let cmd = if visible { SW_SHOW } else { SW_HIDE };
        
        // Primary taskbar
        let class_name: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(taskbar) = FindWindowW(PCWSTR(class_name.as_ptr()), PCWSTR::null()) {
            if !taskbar.0.is_null() {
                let is_visible = IsWindowVisible(taskbar).as_bool();
                if is_visible != visible {
                    let _ = ShowWindow(taskbar, cmd);
                }
                if !visible {
                    // More aggressive hiding - move it off screen
                    let _ = SetWindowPos(
                        taskbar,
                        HWND::default(),
                        -10000, -10000, 0, 0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
                    );
                }
            }
        }
        
        // Secondary taskbars (multi-monitor)
        // Use EnumWindows to find all secondary taskbars
        let class_name2: Vec<u16> = "Shell_SecondaryTrayWnd".encode_utf16().chain(std::iter::once(0)).collect();
        let mut taskbars = Vec::new();
        let mut hwnd = FindWindowExW(HWND::default(), HWND::default(), PCWSTR(class_name2.as_ptr()), PCWSTR::null());
        while let Ok(taskbar2) = hwnd {
            if taskbar2.0.is_null() {
                break;
            }
            taskbars.push(taskbar2);
            // Find next secondary taskbar
            hwnd = FindWindowExW(HWND::default(), taskbar2, PCWSTR(class_name2.as_ptr()), PCWSTR::null());
        }
        
        for taskbar2 in taskbars {
            let is_visible = IsWindowVisible(taskbar2).as_bool();
            if is_visible != visible {
                let _ = ShowWindow(taskbar2, cmd);
            }
            if !visible {
                // More aggressive hiding
                let _ = SetWindowPos(
                    taskbar2,
                    HWND::default(),
                    -10000, -10000, 0, 0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE
                );
            }
        }
    }
}

/// Create a tray icon with a dock-like design (3 rounded squares)
fn create_tray_icon(color_hex: &str) -> Result<tray_icon::Icon, tray_icon::BadIcon> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    
    // Parse color
    let hex = color_hex.trim_start_matches('#');
    let (r, g, b) = if hex.len() >= 6 {
        let val = u32::from_str_radix(hex, 16).unwrap_or(0xCBA6F7);
        (((val >> 16) & 0xFF) as u8, ((val >> 8) & 0xFF) as u8, (val & 0xFF) as u8)
    } else {
        (203, 166, 247) // Default purple
    };
    
    // Draw 3 rounded squares representing dock icons
    let square_size = 7;
    let gap = 3;
    let total_width = square_size * 3 + gap * 2;
    let start_x = (SIZE - total_width) / 2;
    let start_y = (SIZE - square_size) / 2;
    
    for i in 0..3 {
        let sx = start_x + i * (square_size + gap);
        for dy in 0..square_size {
            for dx in 0..square_size {
                let x = sx + dx;
                let y = start_y + dy;
                if x < SIZE && y < SIZE {
                    let idx = (y * SIZE + x) * 4;
                    // Slight rounded corners effect
                    let is_corner = (dx == 0 || dx == square_size - 1) && (dy == 0 || dy == square_size - 1);
                    if !is_corner {
                        rgba[idx] = r;
                        rgba[idx + 1] = g;
                        rgba[idx + 2] = b;
                        rgba[idx + 3] = 255;
                    }
                }
            }
        }
    }
    
    tray_icon::Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)
}

struct DockApp {
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    config: Config,
    renderer: Option<Renderer>,
    hovered_item: Option<usize>,
    running_states: Vec<bool>,
    last_process_check: Instant,
    cursor_in_window: bool,
    
    // Animation state
    dock_y_current: f32,
    dock_y_target: f32,
    dock_y_hidden: f32,
    dock_y_visible: f32,
    hide_timer: Option<Instant>,
    show_timer: Option<Instant>,
    icon_scales: Vec<f32>,
    
    // Cursor position for smooth wave effect
    cursor_x: f32,
    cursor_y: f32,
    
    // Drag and drop state
    dragging: bool,
    drag_start_idx: Option<usize>,
    drag_start_x: f32,
    
    // Screen info
    screen_width: u32,
    screen_height: u32,
    
    // Tray
    _tray: Option<tray_icon::TrayIcon>,
    quit_id: Option<tray_icon::menu::MenuId>,
    
    // Hot reload
    config_path: PathBuf,
    config_rx: Option<mpsc::Receiver<Result<Event, notify::Error>>>,
    _watcher: Option<notify::RecommendedWatcher>,
    needs_reload: bool,
    last_config_modified: Option<SystemTime>,
    last_config_poll: Instant,
    
    // Tooltip
    tooltip: Option<Tooltip>,
    
    // Taskbar state
    taskbar_hidden: bool,
    last_taskbar_check: Instant,
    
    // Mouse polling
    last_mouse_poll: Instant,
    
    // Fullscreen detection
    fullscreen_active: bool,
    last_fullscreen_check: Instant,
    
    // Z-order maintenance
    last_zorder_reassert: Instant,
    
    // Frame timing for delta-time animation
    last_frame_time: Instant,
}

impl DockApp {
    fn new(config: Config, config_path: PathBuf) -> Self {
        let n = config.items.len();
        
        // Canonicalize path for reliable file watching
        let config_path = config_path.canonicalize().unwrap_or(config_path);
        
        // Set up file watcher for hot reload
        let (tx, rx) = mpsc::channel();
        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
        }).ok();
        
        Self {
            window: None,
            surface: None,
            config,
            renderer: None,
            hovered_item: None,
            running_states: Vec::new(),
            last_process_check: Instant::now() - PROCESS_CHECK_INTERVAL,
            cursor_in_window: false,
            dock_y_current: 0.0,
            dock_y_target: 0.0,
            dock_y_hidden: 0.0,
            dock_y_visible: 0.0,
            hide_timer: None,
            show_timer: None,
            icon_scales: vec![1.0; n],
            cursor_x: -1000.0,
            cursor_y: -1000.0,
            dragging: false,
            drag_start_idx: None,
            drag_start_x: 0.0,
            screen_width: 1920,
            screen_height: 1080,
            _tray: None,
            quit_id: None,
            config_path,
            config_rx: Some(rx),
            _watcher: watcher,
            needs_reload: false,
            last_config_modified: None,
            last_config_poll: Instant::now(),
            tooltip: None,
            taskbar_hidden: false,
            last_taskbar_check: Instant::now(),
            last_mouse_poll: Instant::now(),
            fullscreen_active: false,
            last_fullscreen_check: Instant::now(),
            last_zorder_reassert: Instant::now(),
            last_frame_time: Instant::now(),
        }
    }
    
    fn start_watching(&mut self) {
        if let Some(watcher) = &mut self._watcher {
            if let Err(e) = watcher.watch(&self.config_path, RecursiveMode::NonRecursive) {
                eprintln!("Failed to watch config: {}", e);
            }
        }
    }
    
    fn check_config_reload(&mut self) {
        // Check notify watcher events
        if let Some(rx) = &self.config_rx {
            while let Ok(event) = rx.try_recv() {
                if let Ok(Event { kind: EventKind::Modify(_), .. }) = event {
                    self.needs_reload = true;
                }
            }
        }
        
        // Fallback: poll file modification time every 500ms
        if self.last_config_poll.elapsed() >= Duration::from_millis(500) {
            self.last_config_poll = Instant::now();
            if let Ok(meta) = std::fs::metadata(&self.config_path) {
                if let Ok(modified) = meta.modified() {
                    if let Some(last) = self.last_config_modified {
                        if modified > last {
                            self.needs_reload = true;
                        }
                    }
                    self.last_config_modified = Some(modified);
                }
            }
        }
    }
    
    fn reload_config(&mut self) {
        if !self.needs_reload {
            return;
        }
        self.needs_reload = false;
        
        // Small delay to let file finish writing
        std::thread::sleep(Duration::from_millis(50));
        
        if let Ok(mut new_config) = Config::load(&self.config_path) {
            let previous_locked = self.config.dock.locked;
            let n = new_config.items.len();
            new_config.dock.locked = previous_locked;
            self.config = new_config;
            
            // Rebuild renderer with new config
            if let Ok(renderer) = Renderer::new(&self.config, &self.config.items) {
                // Resize window if needed
                if let Some(window) = &self.window {
                    let _ = window.request_inner_size(PhysicalSize::new(renderer.width, renderer.height));
                    
                    // Reposition with vertical offset
                    let x = (self.screen_width - renderer.width) / 2;
                    let offset = self.config.dock.negative_vertical_offset;
                    let y_vis = (self.screen_height as i32 - renderer.height as i32 + offset) as u32;
                    self.dock_y_visible = y_vis as f32;
                    self.dock_y_hidden = (self.screen_height + 20) as f32;
                    self.dock_y_target = y_vis as f32;
                    self.dock_y_current = y_vis as f32;
                    window.set_outer_position(PhysicalPosition::new(x as i32, y_vis as i32));
                    
                    // Request redraw to ensure window updates
                    window.request_redraw();
                }
                
                // Resize surface
                if let Some(surface) = &mut self.surface {
                    let _ = surface.resize(
                        NonZeroU32::new(renderer.width).unwrap(),
                        NonZeroU32::new(renderer.height).unwrap(),
                    );
                }
                
                self.renderer = Some(renderer);
            }
            
            self.running_states = vec![false; n];
            self.icon_scales = vec![1.0; n];
            self.last_process_check = Instant::now() - PROCESS_CHECK_INTERVAL;
            
            // Show dock after reload and prevent immediate hiding
            // Give user time to see the changes (2 seconds grace period)
            self.dock_y_target = self.dock_y_visible;
            self.hide_timer = None;
        }
    }

    fn redraw(&mut self) {
        // Prepare drag state for rendering (before borrowing surface)
        let drag_state = if self.dragging {
            self.drag_start_idx.map(|idx| (idx, self.get_drop_index(), self.cursor_x))
        } else {
            None
        };
        
        let Some(surface) = &mut self.surface else { return };
        let Some(renderer) = &self.renderer else { return };

        let mut buffer = surface.buffer_mut().unwrap();
        
        renderer.render(
            &mut buffer,
            &self.config.items,
            &self.running_states,
            self.hovered_item,
            &self.icon_scales,
            drag_state,
        );

        let _ = buffer.present();
    }

    fn update_running_states(&mut self) {
        if self.last_process_check.elapsed() < PROCESS_CHECK_INTERVAL {
            return;
        }
        self.last_process_check = Instant::now();

        let running = app_monitor::get_running_executables();
        self.running_states = self.config.items
            .iter()
            .map(|item| app_monitor::is_running(&item.path, &running))
            .collect();
    }

    fn launch_item(&self, index: usize) {
        if let Some(item) = self.config.items.get(index) {
            // Handle special system items
            if let Some(special) = &item.special {
                self.launch_special(special);
                return;
            }
            
            // Regular app launch
            if item.path.as_os_str().is_empty() {
                return;
            }
            
            // Try to focus existing window first
            if window_focus::focus_existing_window(&item.path) {
                return;
            }
            
            // No existing window found, launch new instance
            let mut cmd = Command::new(&item.path);
            if !item.args.is_empty() {
                cmd.args(&item.args);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            }
            let _ = cmd.spawn();
        }
    }
    
    #[cfg(windows)]
    fn launch_special(&self, special: &str) {
        use std::os::windows::process::CommandExt;
        
        match special {
            "start_menu" => {
                // Ctrl+Esc opens Start Menu
                let script = r#"Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('^{ESC}')"#;
                let _ = Command::new("powershell")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "recycle_bin" => {
                let _ = Command::new("explorer")
                    .arg("shell:RecycleBinFolder")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "settings" => {
                let _ = Command::new("cmd")
                    .args(["/c", "start", "ms-settings:"])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "show_desktop" => {
                // Use Shell.Application COM object
                let _ = Command::new("powershell")
                    .args(["-Command", "(New-Object -ComObject Shell.Application).ToggleDesktop()"])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "task_view" => {
                // Use explorer shell command for task view
                let _ = Command::new("explorer")
                    .arg("shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "action_center" | "notification_center" => {
                // Open notification center / action center
                let _ = Command::new("explorer")
                    .arg("ms-actioncenter:")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "system_tray" => {
                // Show custom tray popup at cursor
                tray_popup::show_tray_popup_at_cursor();
            }
            "quick_settings" => {
                // Open Windows 11 Quick Settings with Win+A
                let script = r#"$sig = '[DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, int dwExtraInfo);'; $kb = Add-Type -MemberDefinition $sig -Name KB -PassThru; $kb::keybd_event(0x5B,0,0,0); $kb::keybd_event(0x41,0,0,0); $kb::keybd_event(0x41,0,2,0); $kb::keybd_event(0x5B,0,2,0)"#;
                let _ = Command::new("powershell")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "file_explorer" => {
                let _ = Command::new("explorer")
                    .arg(",")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "control_panel" => {
                let _ = Command::new("control")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "run_dialog" => {
                // Open Run dialog
                let _ = Command::new("rundll32")
                    .args(["shell32.dll,#61"])
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "this_pc" | "my_computer" => {
                let _ = Command::new("explorer")
                    .arg("shell:MyComputerFolder")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "documents" => {
                let _ = Command::new("explorer")
                    .arg("shell:Personal")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "downloads" => {
                let _ = Command::new("explorer")
                    .arg("shell:Downloads")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "network" => {
                let _ = Command::new("explorer")
                    .arg("shell:NetworkPlacesFolder")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            "user_folder" | "home" => {
                let _ = Command::new("explorer")
                    .arg("shell:UsersFilesFolder")
                    .creation_flags(0x08000000)
                    .spawn();
            }
            _ => {
                eprintln!("Unknown special item: {}", special);
            }
        }
    }
    
    #[cfg(not(windows))]
    fn launch_special(&self, special: &str) {
        eprintln!("Special items not supported on this platform: {}", special);
    }
    
    /// Empty the Windows recycle bin
    #[cfg(windows)]
    fn empty_recycle_bin(&self) {
        use std::os::windows::process::CommandExt;
        
        // Use PowerShell to empty the recycle bin with confirmation
        let script = r#"Clear-RecycleBin -Force -Confirm:$false"#;
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
            .creation_flags(0x08000000)
            .spawn();
    }
    
    #[cfg(not(windows))]
    fn empty_recycle_bin(&self) {
        eprintln!("Empty recycle bin not supported on this platform");
    }

    fn update_animations(&mut self) -> bool {
        // Compute frame delta time for frame-rate-independent animation.
        // Clamp to 100ms so a stall doesn't cause a huge jump.
        let now = Instant::now();
        let delta = now.duration_since(self.last_frame_time).as_secs_f32().min(0.1);
        self.last_frame_time = now;
        
        // Delta-time-compensated lerp alpha:
        //   base_alpha is tuned for 60 fps (16.67ms); scale it to actual delta so
        //   animation speed is identical regardless of frame rate.
        const TARGET_DT: f32 = 1.0 / 60.0;
        let dock_alpha  = 1.0 - (1.0_f32 - 0.15).powf(delta / TARGET_DT);
        let icon_alpha  = 1.0 - (1.0_f32 - 0.30).powf(delta / TARGET_DT);
        
        let mut animating = false;
        
        // Smooth dock Y position
        let dy = self.dock_y_target - self.dock_y_current;
        if dy.abs() > 0.5 {
            self.dock_y_current += dy * dock_alpha;
            if let Some(window) = &self.window {
                let x = ((self.screen_width as f32 - self.renderer.as_ref().unwrap().width as f32) / 2.0) as i32;
                window.set_outer_position(PhysicalPosition::new(x, self.dock_y_current as i32));
            }
            animating = true;
        }

        // Smooth wave magnification based on cursor distance (like macOS Dock)
        if let Some(renderer) = &self.renderer {
            let icon_size = renderer.icon_size as f32;
            let spacing_x = renderer.spacing.x as f32;
            let padding_left = renderer.padding.left as f32;
            
            // Wider range for wave effect - affects more neighbors
            let mag_range = icon_size * 3.5; 
            let max_scale = self.config.dock.magnification;
            
            for i in 0..self.icon_scales.len() {
                // Calculate icon center X position
                let icon_center_x = padding_left + (i as f32 * (icon_size + spacing_x)) + icon_size / 2.0;
                
                let target = if self.cursor_in_window && self.cursor_x >= 0.0 && !self.dragging {
                    // Distance from cursor to icon center
                    let dist = (self.cursor_x - icon_center_x).abs();
                    
                    if dist < mag_range {
                        // Smoother wave using cosine function for natural falloff
                        let t = dist / mag_range;
                        // Cosine curve gives a nice smooth wave effect
                        let falloff = (1.0 + (t * std::f32::consts::PI).cos()) / 2.0;
                        1.0 + (max_scale - 1.0) * falloff
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                
                let d = target - self.icon_scales[i];
                if d.abs() > 0.001 {
                    self.icon_scales[i] += d * icon_alpha;
                    animating = true;
                } else {
                    self.icon_scales[i] = target;
                }
            }
        }
        
        animating
    }

    fn check_hide(&mut self) {
        if !self.config.dock.auto_hide {
            return;
        }
        let hide_delay = Duration::from_millis(self.config.dock.auto_hide_delay_ms);
        if let Some(t) = self.hide_timer {
            if t.elapsed() >= hide_delay {
                self.dock_y_target = self.dock_y_hidden;
                self.hide_timer = None;
            }
        }
    }
    
    fn check_show(&mut self) {
        if !self.config.dock.auto_hide {
            return;
        }
        // Never reveal on top of a fullscreen app, and discard a timer that
        // matured while fullscreen so the dock doesn't pop up on the way out.
        if self.fullscreen_active {
            self.show_timer = None;
            return;
        }
        let show_delay = Duration::from_millis(self.config.dock.auto_show_delay_ms);
        if let Some(t) = self.show_timer {
            if t.elapsed() >= show_delay {
                self.show_dock();
            }
        }
    }
    
    fn check_taskbar_visibility(&mut self) {
        // Only check if we're configured to hide taskbar
        if !self.config.dock.hide_windows_taskbar {
            return;
        }
        
        // Check periodically and re-hide if needed
        if self.last_taskbar_check.elapsed() < TASKBAR_CHECK_INTERVAL {
            return;
        }
        self.last_taskbar_check = Instant::now();
        
        // Aggressively re-hide taskbar in case Windows restored it
        if self.taskbar_hidden {
            set_taskbar_visibility(false);
        }
    }
    
    #[cfg(windows)]
    fn ensure_topmost(&mut self) {
        if self.last_zorder_reassert.elapsed() < ZORDER_REASSERT_INTERVAL {
            return;
        }
        self.last_zorder_reassert = Instant::now();
        
        // Only reassert when dock is fully settled at its visible position (not animating)
        if (self.dock_y_current - self.dock_y_visible).abs() > 5.0 {
            return;
        }
        
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_NOACTIVATE, SWP_NOSENDCHANGING,
        };
        
        let Some(window) = &self.window else { return };
        let hwnd = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => {
                windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)
            }
            _ => return,
        };
        
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
            );
        }
    }
    
    fn check_fullscreen(&mut self) {
        if !self.config.dock.hide_in_fullscreen {
            return;
        }
        
        if self.last_fullscreen_check.elapsed() < FULLSCREEN_CHECK_INTERVAL {
            return;
        }
        self.last_fullscreen_check = Instant::now();
        
        let was_fullscreen = self.fullscreen_active;
        self.fullscreen_active = is_fullscreen_app_active();
        
        // If fullscreen state changed, update dock visibility
        if self.fullscreen_active && !was_fullscreen {
            // Entering fullscreen - force hide
            self.dock_y_target = self.dock_y_hidden;
            self.hide_timer = None;
        }
    }
    
    fn check_mouse_position(&mut self) {
        if !self.config.dock.auto_hide {
            return;
        }
        
        if self.last_mouse_poll.elapsed() < MOUSE_POLL_INTERVAL {
            return;
        }
        self.last_mouse_poll = Instant::now();
        
        // When a fullscreen app is active we never want to show or move the
        // dock, but we DO still need to clear `cursor_in_window` if it got
        // latched true, otherwise callers relying on that flag keep thinking
        // the cursor is over the dock forever.
        if self.fullscreen_active {
            if self.cursor_in_window {
                self.cursor_in_window = false;
            }
            return;
        }
        
        // Get global cursor position
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            use windows::Win32::Foundation::POINT;
            
            let mut point = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut point).is_ok() {
                let trigger_distance = 2;
                let at_bottom_edge = point.y as u32 >= self.screen_height - trigger_distance;
                
                // Check if cursor is within the dock window bounds
                let in_dock = if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
                    let pos = window.outer_position().unwrap_or(PhysicalPosition::new(0, 0));
                    let dock_x = pos.x;
                    let dock_y = pos.y;
                    let dock_w = renderer.width as i32;
                    let dock_h = renderer.height as i32;
                    
                    point.x >= dock_x && point.x < dock_x + dock_w &&
                    point.y >= dock_y && point.y < dock_y + dock_h
                } else {
                    false
                };
                
                if at_bottom_edge {
                    // Cursor at bottom edge - start show timer or show immediately
                    let show_delay = self.config.dock.auto_show_delay_ms;
                    if show_delay == 0 {
                        self.show_dock();
                    } else if self.show_timer.is_none() && self.dock_y_target != self.dock_y_visible {
                        self.show_timer = Some(Instant::now());
                    }
                    self.cursor_in_window = in_dock;
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                } else {
                    // Not at edge - cancel show timer
                    self.show_timer = None;
                }
                
                if !at_bottom_edge && !in_dock && self.dock_y_target == self.dock_y_visible {
                    // Dock is visible but cursor is not in dock and not at edge - start hide timer
                    if !self.cursor_in_window {
                        self.start_hide();
                    }
                }
                
                // Update cursor_in_window based on actual position
                if !in_dock && self.cursor_in_window {
                    self.cursor_in_window = false;
                    self.start_hide();
                }
            }
        }
    }

    fn show_dock(&mut self) {
        let transitioning = self.dock_y_target != self.dock_y_visible;
        self.dock_y_target = self.dock_y_visible;
        self.hide_timer = None;
        self.show_timer = None;
        // On hidden→visible transition, delay first reassertion by 500ms so
        // SetWindowPos doesn't fire during the animation (~280ms to complete).
        // Don't reset when called as a keep-alive (cursor moving while visible) -
        // that would prevent ensure_topmost() from ever firing while hovering.
        if transitioning {
            self.last_zorder_reassert = Instant::now()
                .checked_sub(ZORDER_REASSERT_INTERVAL - Duration::from_millis(500))
                .unwrap_or_else(Instant::now);
        }
    }
    
    fn show_dock_at_cursor(&mut self) {
        // Get cursor position
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            use windows::Win32::Foundation::POINT;
            
            let mut point = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut point).is_ok() {
                // Position dock centered horizontally at cursor X, at normal bottom position
                if let (Some(window), Some(renderer)) = (&self.window, &self.renderer) {
                    let dock_w = renderer.width as i32;
                    
                    // Center on cursor X, clamped to screen bounds
                    let mut x = point.x - (dock_w / 2);
                    x = x.max(0).min((self.screen_width as i32) - dock_w);
                    
                    // Use normal visible Y position
                    let y = self.dock_y_visible as i32;
                    
                    window.set_outer_position(PhysicalPosition::new(x, y));
                    self.dock_y_current = y as f32;
                }
            }
        }
        
        // Show and focus the dock
        self.show_dock();
    }

    fn start_hide(&mut self) {
        if self.config.dock.auto_hide && self.hide_timer.is_none() {
            self.hide_timer = Some(Instant::now());
        }
    }

    fn setup_tray(&mut self) {
        let menu = Menu::new();
        let quit = MenuItem::new("Quit rDock", true, None);
        let qid = quit.id().clone();
        let _ = menu.append(&quit);
        
        // Create a dock-like tray icon (3 dots/squares)
        let icon = create_tray_icon(&self.config.dock.indicator_color);
        if let Ok(icon) = icon {
            if let Ok(tray) = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("rDock")
                .with_icon(icon)
                .build()
            {
                self._tray = Some(tray);
                self.quit_id = Some(qid);
            }
        }
    }
    
    fn handle_right_click(&mut self, _position: PhysicalPosition<f64>, event_loop: &ActiveEventLoop) {
        use context_menu::{show_context_menu, ContextMenuAction};
        use item_editor::{show_item_editor, DialogResult};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        
        let Some(window) = &self.window else { return };
        
        // Get HWND
        let hwnd = match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => return,
        };
        
        // Get screen coordinates and convert to window-local for hit test
        let (screen_x, screen_y, local_x, local_y) = unsafe {
            let mut point = std::mem::zeroed::<windows::Win32::Foundation::POINT>();
            windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point).ok();
            let screen_x = point.x;
            let screen_y = point.y;
            
            // Convert to window-local coordinates
            let hwnd_handle = windows::Win32::Foundation::HWND(hwnd as *mut _);
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd_handle, &mut point);
            (screen_x, screen_y, point.x, point.y)
        };
        
        // Perform hit test at click time using window-local cursor position
        let clicked_item = if let Some(renderer) = &self.renderer {
            renderer.hit_test(local_x, local_y, &self.config.items, &self.icon_scales)
        } else {
            None
        };
        
        // Check if clicked item is a separator
        let is_separator = clicked_item
            .and_then(|i| self.config.items.get(i))
            .map(|item| item.is_separator())
            .unwrap_or(false);
        
        // Check if clicked item is a recycle bin
        let is_recycle_bin = clicked_item
            .and_then(|i| self.config.items.get(i))
            .and_then(|item| item.special.as_ref())
            .map(|special| special == "recycle_bin")
            .unwrap_or(false);
        
        // Get app name for running non-special items
        let app_name: Option<String> = clicked_item
            .and_then(|i| {
                let item = self.config.items.get(i)?;
                let is_running = self.running_states.get(i).copied().unwrap_or(false);
                if is_running && !item.is_separator() && item.special.is_none() {
                    Some(item.name.clone())
                } else {
                    None
                }
            });
        
        // Show unified context menu
        let action = show_context_menu(hwnd, screen_x, screen_y, clicked_item, self.config.dock.locked, is_separator, is_recycle_bin, app_name.as_deref());
        
        match action {
            ContextMenuAction::AddItem => {
                // Open item editor for new item
                if let DialogResult::Ok(item) = show_item_editor(None, true) {
                    self.config.items.push(item);
                    self.save_config();
                    self.needs_reload = true;
                }
            }
            ContextMenuAction::AddSeparator => {
                self.config.items.push(DockItem::new_separator());
                self.save_config();
                self.needs_reload = true;
            }
            ContextMenuAction::AddSpecial(special_type) => {
                // Open item editor pre-filled with special type
                let name = context_menu::SPECIAL_ITEMS.iter()
                    .find(|(id, _)| *id == special_type)
                    .map(|(_, name)| name.to_string())
                    .unwrap_or_else(|| special_type.clone());
                
                let prefilled = DockItem {
                    name,
                    path: PathBuf::new(),
                    icon: None,
                    args: Vec::new(),
                    separator: false,
                    special: Some(special_type),
                };
                
                if let DialogResult::Ok(item) = show_item_editor(Some(&prefilled), true) {
                    self.config.items.push(item);
                    self.save_config();
                    self.needs_reload = true;
                }
            }
            ContextMenuAction::RemoveItem(idx) => {
                if idx < self.config.items.len() {
                    self.config.items.remove(idx);
                    self.save_config();
                    self.needs_reload = true;
                }
            }
            ContextMenuAction::EditItem(idx) => {
                // Open item editor for existing item
                if idx < self.config.items.len() {
                    let existing = self.config.items[idx].clone();
                    match show_item_editor(Some(&existing), false) {
                        DialogResult::Ok(item) => {
                            self.config.items[idx] = item;
                            self.save_config();
                            self.needs_reload = true;
                        }
                        DialogResult::Remove => {
                            self.config.items.remove(idx);
                            self.save_config();
                            self.needs_reload = true;
                        }
                        DialogResult::Cancel => {}
                    }
                }
            }
            ContextMenuAction::ToggleLock => {
                // Toggle lock state (not persisted - edit config file to change default)
                self.config.dock.locked = !self.config.dock.locked;
            }
            ContextMenuAction::OpenConfig => {
                // Open config in default editor
                let _ = Command::new("cmd")
                    .args(["/c", "start", "", self.config_path.to_str().unwrap_or("")])
                    .spawn();
            }
            ContextMenuAction::SaveConfigAs => {
                // Save config to a new location
                if let Some(path) = context_menu::save_config_dialog(Some(&self.config_path)) {
                    if let Err(e) = self.config.save(&path) {
                        eprintln!("Failed to save config: {}", e);
                    }
                }
            }
            ContextMenuAction::LoadConfig => {
                // Load config from a file and save to default location
                if let Some(path) = context_menu::pick_config_file(Some(&self.config_path)) {
                    match Config::load(&path) {
                        Ok(new_config) => {
                            self.config = new_config;
                            // Save to default config path to persist the loaded config
                            self.save_config();
                            self.needs_reload = true;
                        }
                        Err(e) => {
                            eprintln!("Failed to load config: {}", e);
                        }
                    }
                }
            }
            ContextMenuAction::ResetSettings => {
                // Reset dock settings to defaults, keep items
                self.config.dock = DockSettings::default();
                self.save_config();
                self.needs_reload = true;
            }
            ContextMenuAction::ResetAll => {
                // Write the default config template (full reset)
                if let Err(e) = std::fs::write(&self.config_path, DEFAULT_CONFIG_TEMPLATE) {
                    eprintln!("Failed to write default config: {}", e);
                } else {
                    self.needs_reload = true;
                }
            }
            ContextMenuAction::QuitApp(idx) => {
                if let Some(item) = self.config.items.get(idx) {
                    app_monitor::quit_application(&item.path);
                    // Force a process state refresh
                    self.last_process_check = Instant::now() - PROCESS_CHECK_INTERVAL;
                }
            }
            ContextMenuAction::EmptyRecycleBin => {
                self.empty_recycle_bin();
            }
            ContextMenuAction::Quit => {
                event_loop.exit();
            }
            ContextMenuAction::None => {}
        }
    }
    
    fn save_config(&self) {
        if let Err(e) = self.config.save(&self.config_path) {
            eprintln!("Failed to save config: {}", e);
        }
    }
    
    fn is_animating(&self) -> bool {
        // Check if dock position is animating
        let dock_animating = (self.dock_y_target - self.dock_y_current).abs() > 0.5;
        
        // Check if any icon scale is animating
        let icons_animating = self.icon_scales.iter().any(|&scale| (scale - 1.0).abs() > 0.01);
        
        // Check if hide/show timers are active
        let timer_pending = self.hide_timer.is_some() || self.show_timer.is_some();
        
        // NOTE: deliberately do NOT include `cursor_in_window` here. The icon wave
        // effect drives `icon_scales` which already trip `icons_animating` while
        // the cursor is moving over the dock; once the cursor stops, scales
        // converge to their targets and there is nothing left to animate.
        // Including `cursor_in_window` caused the event loop to run at 60 FPS
        // indefinitely whenever the flag got stuck true (e.g. missed CursorLeft
        // during a spawn-time race, or cursor_in_window flipped true while
        // `fullscreen_active` suppresses the reset path in check_mouse_position).
        dock_animating || icons_animating || timer_pending
    }
    
    fn get_drop_index(&self) -> usize {
        // Calculate which position the cursor is over for dropping
        let Some(renderer) = &self.renderer else { return 0 };
        
        let icon_size = renderer.icon_size as f32;
        let spacing = renderer.spacing.x as f32;
        let padding_left = renderer.padding.left as f32;
        let num_items = self.config.items.len();
        
        if num_items == 0 {
            return 0;
        }
        
        // Calculate relative position within the icons area
        let rel_x = self.cursor_x - padding_left;
        
        // Each item slot is (icon_size + spacing) wide, last one just icon_size
        let slot_width = icon_size + spacing;
        
        if rel_x <= 0.0 {
            return 0;
        }
        
        // Find which slot we're in
        let slot = (rel_x / slot_width) as usize;
        let within_slot = rel_x - (slot as f32 * slot_width);
        
        // If we're in the right half of the slot, drop after this item
        if within_slot > icon_size / 2.0 {
            (slot + 1).min(num_items)
        } else {
            slot.min(num_items)
        }
    }
}

impl ApplicationHandler for DockApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Fail fast if no monitor is enumerable. Returning early instead would
        // leave a live process with no window forever, because on Windows winit
        // emits `Resumed` only once at event-loop init (winit 0.30.12
        // platform_impl/windows/event_loop/runner.rs: `if init { ... Resumed }`)
        // - there is no second chance to build the window. A panic here is
        // recorded by the hook in `main` and exits, so the logon task can start
        // a fresh instance.
        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .expect("No monitor found");
        
        let screen = monitor.size();
        self.screen_width = screen.width;
        self.screen_height = screen.height;

        let renderer = Renderer::new(&self.config, &self.config.items)
            .expect("Failed to create renderer");
        
        let dock_w = renderer.width;
        let dock_h = renderer.height;

        let x = (screen.width - dock_w) / 2;
        let offset = self.config.dock.negative_vertical_offset;
        // Positive offset = move down (bury into edge)
        let y_vis = (screen.height as i32 - dock_h as i32 + offset) as u32;
        // When hidden, push dock fully off-screen so cursor can't enter it directly.
        // check_mouse_position() handles detection via global cursor polling.
        let y_hid = screen.height + 20;
        
        self.dock_y_visible = y_vis as f32;
        self.dock_y_hidden = y_hid as f32;
        self.dock_y_current = y_vis as f32;
        self.dock_y_target = y_vis as f32;

        let attrs = Window::default_attributes()
            .with_title("rDock")
            .with_inner_size(PhysicalSize::new(dock_w, dock_h))
            .with_position(PhysicalPosition::new(x as i32, y_vis as i32))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_skip_taskbar(true);

        let window = Rc::new(event_loop.create_window(attrs).unwrap());
        
        // Set position again after creation - with_position doesn't always work
        window.set_outer_position(PhysicalPosition::new(x as i32, y_vis as i32));
        
        let ctx = softbuffer::Context::new(window.clone()).unwrap();
        let mut surface = Surface::new(&ctx, window.clone()).unwrap();
        surface.resize(NonZeroU32::new(dock_w).unwrap(), NonZeroU32::new(dock_h).unwrap()).unwrap();

        self.window = Some(window);
        self.surface = Some(surface);
        self.renderer = Some(renderer);
        self.running_states = vec![false; self.config.items.len()];
        self.icon_scales = vec![1.0; self.config.items.len()];
        
        self.setup_tray();
        self.start_watching();
        
        // Initialize tooltip with config background color
        if let Some(window) = &self.window {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) {
                let hwnd = windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _);
                // winit's skip_taskbar only drops the taskbar button; without
                // WS_EX_TOOLWINDOW the dock still shows up in Alt-Tab (even when
                // parked off-screen), hijacking the switch.
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
                    };
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    SetWindowLongPtrW(
                        hwnd,
                        GWL_EXSTYLE,
                        (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize),
                    );
                }
                self.tooltip = Tooltip::new_with_color(hwnd, &self.config.dock.background_color);
            }
        }
        
        // Hide Windows taskbar if configured
        if self.config.dock.hide_windows_taskbar && !self.taskbar_hidden {
            set_taskbar_visibility(false);
            self.taskbar_hidden = true;
        }
        
        // Force position by starting slightly off and animating to correct position
        // This works around a winit/Windows issue where initial position is ignored
        self.dock_y_current = y_vis as f32 + 10.0;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
    
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Restore taskbar when exiting
        if self.taskbar_hidden {
            set_taskbar_visibility(true);
            self.taskbar_hidden = false;
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::RedrawRequested => {
                self.check_config_reload();
                self.reload_config();
                self.update_running_states();
                self.check_hide();
                self.check_show();
                self.check_taskbar_visibility();
                self.redraw();
            }

            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_in_window = true;
                self.cursor_x = position.x as f32;
                self.cursor_y = position.y as f32;
                
                // Only show dock immediately if it's already intentionally showing/visible.
                // If hiding or hidden, respect the show delay via show_timer.
                let dock_is_showing = self.dock_y_target == self.dock_y_visible;
                if dock_is_showing {
                    self.show_dock();
                } else if self.show_timer.is_none() {
                    self.show_timer = Some(Instant::now());
                }
                
                // Check if we should start dragging (mouse moved enough while button held)
                if !self.dragging && self.drag_start_idx.is_some() && !self.config.dock.locked {
                    let dx = (self.cursor_x - self.drag_start_x).abs();
                    if dx > 5.0 {
                        // Start actual drag
                        self.dragging = true;
                    }
                }
                
                if !self.dragging {
                    if let Some(renderer) = &self.renderer {
                        let new_hovered = renderer.hit_test(
                            position.x as i32,
                            position.y as i32,
                            &self.config.items,
                            &self.icon_scales,
                        );
                        self.hovered_item = new_hovered;
                        
                        // Update tooltip
                        if let Some(tooltip) = &mut self.tooltip {
                            if let Some(idx) = new_hovered {
                                if let Some(item) = self.config.items.get(idx) {
                                    if !item.is_separator() && !item.name.is_empty() {
                                        // Get screen position for tooltip
                                        if let Some(window) = &self.window {
                                            let win_pos = window.outer_position().unwrap_or_default();
                                            let screen_x = win_pos.x + position.x as i32;
                                            let screen_y = win_pos.y;
                                            tooltip.show(&item.name, screen_x, screen_y);
                                        }
                                    } else {
                                        tooltip.hide();
                                    }
                                }
                            } else {
                                tooltip.hide();
                            }
                        }
                    }
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }

            WindowEvent::CursorLeft { .. } => {
                self.cursor_in_window = false;
                self.cursor_x = -1000.0;
                self.cursor_y = -1000.0;
                self.hovered_item = None;
                // Cancel any drag in progress
                self.dragging = false;
                self.drag_start_idx = None;
                // Only start hide timer if dock is visible (prevents race conditions)
                if (self.dock_y_current - self.dock_y_visible).abs() < 5.0 {
                    self.start_hide();
                }
                // Hide tooltip
                if let Some(tooltip) = &mut self.tooltip {
                    tooltip.hide();
                }
            }

            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                self.drag_start_idx = None;

                #[cfg(windows)]
                let (click_x, click_y) = {
                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

                    let Some(window) = &self.window else { return };
                    let hwnd = match window.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Win32(h)) => {
                            windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)
                        }
                        _ => return,
                    };
                    let mut point = windows::Win32::Foundation::POINT::default();
                    unsafe {
                        if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point).is_err()
                            || !windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point).as_bool()
                        {
                            return;
                        }
                    }
                    (point.x as f32, point.y as f32)
                };
                #[cfg(not(windows))]
                let (click_x, click_y) = (self.cursor_x, self.cursor_y);

                self.cursor_x = click_x;
                self.cursor_y = click_y;
                self.drag_start_x = self.cursor_x;
                // Track click start for both launching (always) and dragging (if unlocked).
                self.drag_start_idx = self.renderer.as_ref().and_then(|renderer| {
                    renderer.hit_test(click_x as i32, click_y as i32, &self.config.items, &self.icon_scales)
                });
            }
            
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                if self.dragging {
                    // Complete the drag - reorder items
                    if let Some(from_idx) = self.drag_start_idx {
                        let to_idx = self.get_drop_index();
                        if to_idx != from_idx && to_idx != from_idx + 1 {
                            // Remove from old position and insert at new position
                            let item = self.config.items.remove(from_idx);
                            let insert_idx = if to_idx > from_idx { to_idx - 1 } else { to_idx };
                            self.config.items.insert(insert_idx, item);
                            self.save_config();
                            self.needs_reload = true;
                        }
                    }
                    self.dragging = false;
                    self.drag_start_idx = None;
                } else if let Some(index) = self.drag_start_idx {
                    // Was a click, not a drag - launch the item
                    // Don't launch separators
                    if !self.config.items.get(index).map(|i| i.is_separator()).unwrap_or(false) {
                        self.launch_item(index);
                    }
                    self.drag_start_idx = None;
                }
            }
            
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                // Cancel any drag
                self.dragging = false;
                self.drag_start_idx = None;
                // Get cursor position for context menu
                let pos = PhysicalPosition::new(self.cursor_x as f64, self.cursor_y as f64);
                self.handle_right_click(pos, event_loop);
            }

            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Handle tray menu
        if let Ok(event) = MenuEvent::receiver().try_recv() {
            if Some(&event.id) == self.quit_id.as_ref() {
                event_loop.exit();
                return;
            }
        }
        
        // Handle tray icon clicks
        if let Ok(event) = TrayIconEvent::receiver().try_recv() {
            // Check for left click event
            if matches!(event, TrayIconEvent::Click { button, .. } if matches!(button, tray_icon::MouseButton::Left)) {
                // Show dock at cursor position when tray icon is clicked
                self.show_dock_at_cursor();
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        }
        
        // Poll mouse position to detect cursor at screen edge
        self.check_mouse_position();
        
        // Check for fullscreen apps
        self.check_fullscreen();

        // Consume the hide/show timers here, not only from `RedrawRequested`.
        // While hidden, the dock is parked fully off-screen
        // (`dock_y_hidden = screen_height + 20`), so Windows may deliver no
        // paint at all; a matured `show_timer` would then never be acted upon
        // and the dock would never reveal. That is the reproduced "first
        // approach does nothing" failure. `about_to_wait` runs on the wake
        // timer regardless of paint, and `is_animating()` below then sees the
        // new target and requests the redraw that drives the slide.
        self.check_hide();
        self.check_show();

        // Step the animation here as well. `update_animations()` previously ran
        // only from `RedrawRequested`, so with the dock parked off-screen and no
        // paint arriving, `dock_y_current` never advanced even though
        // `show_dock()` had already set `dock_y_target = dock_y_visible`. The
        // show-trigger then refuses to start a fresh timer (it requires
        // `dock_y_target != dock_y_visible`), latching the dock hidden
        // permanently - the reveal failure reproduced at 7/10. Driving position
        // from the wake timer breaks that latch; `redraw()` stays paint-driven,
        // and stepping was removed from `RedrawRequested` so a frame is never
        // advanced twice.
        if self.update_animations() {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        
        // Re-assert topmost z-order so dock stays above other topmost windows (e.g. Warp)
        #[cfg(windows)]
        self.ensure_topmost();

        // Check if we need to animate
        let needs_animation = self.is_animating();
        let needs_process_check = self.last_process_check.elapsed() >= PROCESS_CHECK_INTERVAL;
        let needs_config_check = self.last_config_poll.elapsed() >= Duration::from_millis(500);
        let needs_mouse_check = self.last_mouse_poll.elapsed() >= MOUSE_POLL_INTERVAL;
        let needs_fullscreen_check = self.last_fullscreen_check.elapsed() >= FULLSCREEN_CHECK_INTERVAL;
        
        if needs_animation {
            // Animating - run at 60fps
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + ANIMATION_FRAME_TIME
            ));
        } else if needs_process_check || needs_config_check || self.needs_reload || needs_mouse_check || needs_fullscreen_check {
            // Need to check something - do it now then wait
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(50)
            ));
        } else {
            // Idle - wait for events, but wake up periodically to check processes and mouse
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + MOUSE_POLL_INTERVAL.min(PROCESS_CHECK_INTERVAL)
            ));
        }
    }
}

const DEFAULT_CONFIG_TEMPLATE: &str = r##"# ╔═══════════════════════════════════════════════════════════╗
# ║                  rDock Configuration                      ║
# ║       Lightweight Windows Dock with Custom Icons         ║
# ╚═══════════════════════════════════════════════════════════╝

[dock]
# ─── Size & Layout ───────────────────────────────────────────
icon_size = 48                     # Icon size in pixels (default: 48)
spacing = 12                       # Space between icons in pixels (default: 12)
padding = [0, 12]                  # Dock padding [horizontal, vertical] (default: [0, 12])
negative_vertical_offset = 8       # Push dock DOWN into bottom edge in pixels (default: 8)

# ─── Appearance ──────────────────────────────────────────────
background_color = "#1a1928"       # Dock background color (hex, default: #1a1928)
background_opacity = 1.0           # Background transparency 0.0-1.0 (default: 1.0)
corner_radius = 12                 # Corner roundness in pixels (default: 12)
indicator_color = "#f38ba8"        # Color for running app indicators (default: #f38ba8)

# ─── Behavior ────────────────────────────────────────────────
auto_hide = true                   # Hide dock when not in use (default: true)
auto_hide_delay_ms = 250           # Delay before hiding in ms (default: 250)
auto_show_delay_ms = 250           # Delay before showing when cursor hits edge in ms (default: 250)
magnification = 1.5                # Icon magnification on hover, 1.0 = no zoom (default: 1.5)
locked = true                      # Prevent drag reordering of icons (default: true)

# ─── Windows Integration ─────────────────────────────────────
hide_windows_taskbar = true        # Hide Windows taskbar when dock is active (default: true)
hide_in_fullscreen = true          # Hide dock when fullscreen app/game is active (default: true)

# ═══════════════════════════════════════════════════════════
# Dock Items
# ═══════════════════════════════════════════════════════════
# Each [[items]] section defines an application in the dock.
# Required: name, path (for apps) OR special (for system items)
# Optional: icon, args (command line arguments)
#
# Special items: file_explorer, settings, recycle_bin, show_desktop,
#                task_view, action_center, control_panel, run_dialog
#
# To add a visual separator between icons:
# [[items]]
# separator = true
#
# Drag items to reorder them (unless locked = true above)
# ═══════════════════════════════════════════════════════════

[[items]]
name = "Start Menu"
special = "start_menu"

[[items]]
name = "Recycle Bin"
special = "recycle_bin"

[[items]]
name = "This PC"
special = "this_pc"

[[items]]
name = "User Folder"
special = "user_folder"

[[items]]
name = "---"
separator = true

[[items]]
name = "Settings"
special = "settings"

[[items]]
name = "Action Center"
special = "action_center"

[[items]]
name = "System Tray (Hidden Icons)"
special = "system_tray"

[[items]]
name = "Quick Settings"
special = "quick_settings"

[[items]]
name = "Show Desktop"
special = "show_desktop"

[[items]]
name = "File Explorer"
special = "file_explorer"

[[items]]
name = "Documents"
special = "documents"

[[items]]
name = "Downloads"
special = "downloads"

[[items]]
name = "Network"
special = "network"

[[items]]
name = "Control Panel"
special = "control_panel"

[[items]]
name = "Task View"
special = "task_view"

[[items]]
name = "Run Dialog"
special = "run_dialog"
"##;

fn write_default_config(path: &std::path::Path) -> Result<()> {
    std::fs::write(path, DEFAULT_CONFIG_TEMPLATE)?;
    Ok(())
}

fn get_config_dir() -> std::path::PathBuf {
    // Use ~/.config/rdock on all platforms
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(home).join(".config").join("rdock")
}

fn main() -> Result<()> {
    env_logger::init();

    // `windows_subsystem = "windows"` means there is no stderr to inherit, so
    // a panic would otherwise disappear without a trace: no console output, no
    // Windows Event Log entry. Mirror panics to a file next to the config.
    std::panic::set_hook(Box::new(|info| {
        let dir = get_config_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("panic.log"))
        {
            use std::io::Write;
            let _ = writeln!(f, "[{:?}] {}", std::time::SystemTime::now(), info);
        }
    }));

    // Config lives in ~/.config/rdock/config.toml
    let config_dir = get_config_dir();
    let config_path = config_dir.join("config.toml");
    
    let config = if config_path.exists() {
        Config::load(&config_path)?
    } else {
        // Create config directory and generate default config
        std::fs::create_dir_all(&config_dir)?;
        write_default_config(&config_path)?;
        Config::load(&config_path)?
    };

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = DockApp::new(config, config_path);
    event_loop.run_app(&mut app)?;

    Ok(())
}
