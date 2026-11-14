#Requires -Version 7
# Runs INSIDE the logged-on console session (started by the verify-rdock-<run> scheduled task):
# launches a second, isolated rDock, drives it with Win32 window messages, captures evidence, stops it by PID.
# Everything it writes lives under %TEMP%\verify-rdock\ (runs\<RunId>\ and bin\).
# Feature and checkout come from runs\<RunId>\params.json (written by rdock-remote.ps1) because schtasks /tr is capped at 261 chars.
param([Parameter(Mandatory)][string]$RunId)
$ErrorActionPreference = 'Stop'
$Root = Join-Path $env:TEMP 'verify-rdock'
$Run = Join-Path $Root "runs\$RunId"
$params = Get-Content (Join-Path $Run 'params.json') -Raw | ConvertFrom-Json
$Feature = $params.feature; $Checkout = $params.checkout
if ($Feature -notin 'launch-click', 'hot-reload', 'all') { throw "unknown feature '$Feature'" }
$Exe = Join-Path $Checkout 'target\x86_64-pc-windows-msvc\release\rdock.exe'
$checks = [Collections.Generic.List[object]]::new()
function Check([string]$name, [bool]$pass, $detail) { $checks.Add([pscustomobject]@{ name = $name; pass = $pass; detail = $detail }) }
function Finish($extra) {
    $o = [ordered]@{ run = $RunId; feature = $Feature; pass = (@($checks | Where-Object { -not $_.pass }).Count -eq 0 -and $checks.Count -gt 0); checks = $checks }
    if ($extra) { foreach ($k in $extra.Keys) { $o[$k] = $extra[$k] } }
    $o | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8NoBOM (Join-Path $Run 'done.json')
}
# Identity records let rdock-remote.ps1 stop exactly this helper and its dock (PID plus start time) if the run times out.
function Record([string]$file, $proc) { @{ pid = $proc.Id; start_ticks = $proc.StartTime.ToUniversalTime().Ticks } | ConvertTo-Json -Compress | Set-Content -Encoding utf8NoBOM (Join-Path $Run $file) }
Record 'helper.json' (Get-Process -Id $PID)
Start-Transcript -Path (Join-Path $Run 'console.log') | Out-Null

try {

    Add-Type -AssemblyName System.Drawing
    Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class RD {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    public static string Text(IntPtr h) { var s = new StringBuilder(256); GetWindowText(h, s, 256); return s.ToString(); }
    public static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
    public static List<IntPtr> Of(uint pid) {
        var r = new List<IntPtr>();
        EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) r.Add(h); return true; }, IntPtr.Zero);
        return r;
    }
}
'@
    [void][RD]::SetProcessDpiAwarenessContext([IntPtr]::new(-4))  # per-monitor v2, so rects and screenshots are physical pixels like rDock's

    function Shot([string]$name, [int]$x = [RD]::GetSystemMetrics(76), [int]$y = [RD]::GetSystemMetrics(77), [int]$w = [RD]::GetSystemMetrics(78), [int]$h = [RD]::GetSystemMetrics(79)) {
        $bmp = [Drawing.Bitmap]::new($w, $h)
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
        $lit = 0; $n = 0
        for ($i = 0; $i -lt 48; $i++) { for ($j = 0; $j -lt 27; $j++) {
            $c = $bmp.GetPixel([int](($i + 0.5) * $w / 48), [int](($j + 0.5) * $h / 27)); $n++
            if ($c.R -gt 16 -or $c.G -gt 16 -or $c.B -gt 16) { $lit++ } } }
        $path = Join-Path $Run "$name.png"
        $bmp.Save($path, [Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $bmp.Dispose()
        [pscustomobject]@{ file = "$name.png"; rect = "$x,$y ${w}x$h"; lit_fraction = [math]::Round($lit / $n, 3) }
    }
    function WinState($procId) {
        foreach ($h in [RD]::Of([uint32]$procId)) {
            $wr = [RD+RECT]::new(); $cr = [RD+RECT]::new()
            [void][RD]::GetWindowRect($h, [ref]$wr); [void][RD]::GetClientRect($h, [ref]$cr)
            [pscustomobject]@{
                hwnd = ('0x{0:X}' -f $h.ToInt64()); title = [RD]::Text($h); class = [RD]::Class($h); visible = [RD]::IsWindowVisible($h)
                topmost = (([RD]::GetWindowLong($h, -20) -band 0x8) -ne 0); x = $wr.L; y = $wr.T; client_w = $cr.R; client_h = $cr.B; dpi = [RD]::GetDpiForWindow($h)
            }
        }
    }
    function Dock($procId) { WinState $procId | Where-Object { $_.title -eq 'rDock' -and $_.visible } | Select-Object -First 1 }
    # Mirrors renderer.rs Renderer::new for the verification config below (padding [0,12], spacing 12, items: app, separator, special).
    function Expect([int]$icon) {
        $w = 3 * $icon + 2 * 12 + [math]::Floor($icon * 0.4)
        $total = $icon + 12 + [math]::Floor($icon / 3) + 12 + $icon
        [pscustomobject]@{ w = $w; h = $icon + 24 + [math]::Floor($icon * 0.2) + 4; item0_x = [int][math]::Floor(($w - $total) / 2 + $icon / 2); item0_y = 12 + [int]($icon / 2) }
    }
    function WriteConfig([int]$icon) {
        $toml = @"
[dock]
icon_size = $icon
spacing = 12
padding = [0, 12]
negative_vertical_offset = 0
background_color = "#1a1928"
background_opacity = 1.0
indicator_color = "#f38ba8"
auto_hide = false
magnification = 1.0
locked = true
hide_windows_taskbar = false
hide_in_fullscreen = false

[[items]]
name = "Verify Probe"
path = '$probe'
args = ['/c', 'echo', 'rdock-click-$RunId>', '$clicked']

[[items]]
name = "---"
separator = true

[[items]]
name = "This PC"
special = "this_pc"
"@
        [IO.File]::WriteAllText($cfg, $toml, [Text.UTF8Encoding]::new($false))
    }

    # 1. Session usable: console, unlocked, screen renders.
    $sess = (Get-Process -Id $PID).SessionId
    $locked = @(Get-Process LogonUI -ErrorAction SilentlyContinue | Where-Object SessionId -EQ $sess).Count -gt 0
    $pre = Shot 'screen-pre'
    Check 'console session unlocked' (-not $locked) "session=$sess logonui=$locked"
    Check 'screen not black' ($pre.lit_fraction -gt 0.02) $pre
    if ($locked -or $pre.lit_fraction -le 0.02) { throw 'desktop is locked or renders black; needs the user to unlock hal9k-win' }

    # 2. Isolated instance: own HOME (rDock reads %HOME%\.config\rdock\config.toml), own probe exe, no taskbar hiding.
    $home_ = Join-Path $Run 'home'; $cfgDir = Join-Path $home_ '.config\rdock'; $cfg = Join-Path $cfgDir 'config.toml'
    $probe = Join-Path $Root 'bin\rdock-verify-probe.exe'; $clicked = Join-Path $Run 'clicked.txt'
    New-Item -ItemType Directory -Force $cfgDir, (Split-Path $probe) | Out-Null
    if (-not (Test-Path $probe)) { Copy-Item "$env:SystemRoot\System32\cmd.exe" $probe }  # unique exe name: rDock focuses an existing window of the same exe name instead of launching
    Check 'isolated config did not pre-exist' (-not (Test-Path $cfg)) $cfg
    WriteConfig 48
    $userDocks = @(Get-Process rdock -ErrorAction SilentlyContinue | ForEach-Object { [pscustomobject]@{ pid = $_.Id; path = $_.Path; start = $_.StartTime.ToString('o') } })

    # 3. Launch and wait until usable: visible "rDock" window at the expected size, position settled.
    $env:HOME = $home_; $env:RUST_LOG = 'info'
    $p = Start-Process -FilePath $Exe -PassThru -RedirectStandardOutput (Join-Path $Run 'rdock.out') -RedirectStandardError (Join-Path $Run 'rdock.err')
    Record 'dock.json' $p
    $e48 = Expect 48; $ready = $null; $last = $null; $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 20 -and -not $ready) {
        Start-Sleep -Milliseconds 150
        $d = Dock $p.Id
        if ($d -and $last -and $d.y -eq $last.y -and $d.client_w -eq $e48.w -and $d.client_h -eq $e48.h) { $ready = $d }
        $last = $d
    }
    Check 'dock window ready' ($null -ne $ready) @{ expected = $e48; got = $last; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1) }
    if (-not $ready) { throw 'dock window never became ready' }
    Start-Sleep -Milliseconds 400
    $before = Shot 'dock-before' ($ready.x - 40) ($ready.y - 60) ($ready.client_w + 80) ($ready.client_h + 60)
    $hwnd = [IntPtr][Convert]::ToInt64($ready.hwnd, 16)
    if ($params.hold_seconds) { Start-Sleep -Seconds $params.hold_seconds }  # simulates a hung drive with the dock up, to prove the timeout stop path

    if ($Feature -in 'launch-click', 'all') {
        # 4a. Click item 0 ("Verify Probe") with posted client-coordinate mouse messages; the real cursor never moves.
        $lp = [IntPtr](($e48.item0_y -shl 16) -bor $e48.item0_x)
        [void][RD]::PostMessage($hwnd, 0x0200, [IntPtr]0, $lp)  # WM_MOUSEMOVE -> CursorMoved -> hovered_item = 0
        [void][RD]::PostMessage($hwnd, 0x0201, [IntPtr]1, $lp)  # WM_LBUTTONDOWN (MK_LBUTTON)
        [void][RD]::PostMessage($hwnd, 0x0202, [IntPtr]0, $lp)  # WM_LBUTTONUP -> launch_item(0)
        $sw.Restart(); while (-not (Test-Path $clicked) -and $sw.Elapsed.TotalSeconds -lt 10) { Start-Sleep -Milliseconds 100 }
        $content = if (Test-Path $clicked) { (Get-Content $clicked -Raw).Trim() } else { $null }
        Check 'click launched item 0 (probe wrote clicked.txt)' ($content -eq "rdock-click-$RunId") @{ point = "$($e48.item0_x),$($e48.item0_y)"; content = $content; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1) }
    }
    if ($Feature -in 'hot-reload', 'all') {
        # 4b. Edit the config file the way a user would; the running dock must resize without restart.
        WriteConfig 64
        $e64 = Expect 64; $after = $null; $sw.Restart()
        while ($sw.Elapsed.TotalSeconds -lt 10 -and -not $after) { Start-Sleep -Milliseconds 150; $d = Dock $p.Id; if ($d -and $d.client_w -eq $e64.w -and $d.client_h -eq $e64.h) { $after = $d } }
        Check 'hot reload resized dock (icon_size 48 -> 64)' ($null -ne $after) @{ expected = $e64; got = (Dock $p.Id); seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1) }
        Check 'same process after reload' (-not $p.HasExited) $p.Id
    }
    Start-Sleep -Milliseconds 400
    $d = Dock $p.Id
    $afterShot = if ($d) { Shot 'dock-after' ($d.x - 40) ($d.y - 60) ($d.client_w + 80) ($d.client_h + 60) } else { $null }
    $fullAfter = Shot 'screen-after'
    $p.Refresh()
    $procState = [pscustomobject]@{ pid = $p.Id; path = $p.Path; session = $p.SessionId; threads = $p.Threads.Count; handles = $p.HandleCount; private_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); windows = @(WinState $p.Id) }
    $procState | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8NoBOM (Join-Path $Run 'process.json')
    Copy-Item $cfg (Join-Path $Run 'config-final.toml')

    # 5. Stop only our instance: WM_CLOSE to its window (clean tray-icon removal), then by PID if needed.
    [void][RD]::PostMessage($hwnd, 0x0010, [IntPtr]0, [IntPtr]0)
    if (-not $p.WaitForExit(5000)) { Stop-Process -Id $p.Id -Force; $p.WaitForExit(5000) | Out-Null }
    Check 'our dock stopped' $p.HasExited @{ pid = $p.Id; exit = $p.ExitCode }
    $userAfter = @(Get-Process rdock -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
    Check 'user rdock untouched' (@($userDocks | Where-Object { $_.pid -notin $userAfter }).Count -eq 0) @{ before = $userDocks; after = $userAfter }
    Finish @{ exe = $Exe; exe_sha256 = (Get-FileHash $Exe).Hash; screenshots = @($pre, $before, $afterShot, $fullAfter); process = $procState }
}
catch {
    Check 'no exception' $false "$($_.Exception.Message) @ $($_.InvocationInfo.PositionMessage)"
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    Finish $null
}
finally { Stop-Transcript | Out-Null }
