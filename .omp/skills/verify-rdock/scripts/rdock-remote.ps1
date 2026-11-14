#Requires -Version 7
# Runs on hal9k-win over ssh (session 0, no desktop). It never shows a window itself:
# the GUI drive runs in the logged-on console through a temporary scheduled task named verify-rdock-<run>.
#   -Action doctor                    read-only state report (JSON)
#   -Action build                     cargo build the staged source into <Checkout>\target\x86_64-pc-windows-msvc\release
#   -Action drive -RunId <id> [-Feature launch-click|hot-reload|all] [-LeaseOwner <name>] [-DriveTimeoutSeconds 180]
#   -Action cleanup [-LeaseOwner <name>]   end+delete verify-rdock-* tasks, stop our helpers and docks, release our lease, remove %TEMP%\verify-rdock
# Stop order on every exit path: end the task, stop the helper, stop its docks, confirm all exited; only then delete the
# task and release the lease. If exit cannot be confirmed the lease is kept and the script exits 3.
param(
    [Parameter(Mandatory)][ValidateSet('doctor', 'build', 'drive', 'cleanup')][string]$Action,
    [string]$RunId = '',
    [ValidateSet('launch-click', 'hot-reload', 'all')][string]$Feature = 'launch-click',
    [string]$Checkout = 'D:\rDock',
    [string]$LeaseOwner = 'verify-rdock',
    [int]$LeaseWaitMinutes = 30,
    [int]$DriveTimeoutSeconds = 180,
    [int]$HoldSeconds = 0  # test hook: the console helper sleeps this long after the dock is ready (forces the timeout path)
)
$ErrorActionPreference = 'Stop'
$Root = Join-Path $env:TEMP 'verify-rdock'
$Exe = Join-Path $Checkout 'target\x86_64-pc-windows-msvc\release\rdock.exe'
$Lease = Join-Path $env:TEMP 'verify-desktop.lease'  # shared by every agent that drives this console

function Get-ConsoleState {
    $lines = @(query user 2>$null)
    $sid = $null; $state = $null
    foreach ($l in $lines) { if ($l -match '^\s*>?ranmil\s+console\s+(\d+)\s+(\w+)') { $sid = [int]$Matches[1]; $state = $Matches[2] } }
    $logonUi = @(Get-Process LogonUI -ErrorAction SilentlyContinue | Where-Object SessionId -EQ $sid)
    [pscustomobject]@{ query_user = ($lines -join "`n"); console_session = $sid; state = $state; logonui_in_console = ($logonUi.Count -gt 0) }
}

# A recorded process is ours only if both PID and start time still match (PIDs get reused).
function Get-Recorded([string]$file) {
    if (-not (Test-Path $file)) { return }
    $r = Get-Content $file -Raw | ConvertFrom-Json
    $p = Get-Process -Id $r.pid -ErrorAction SilentlyContinue
    if ($p -and $p.StartTime.ToUniversalTime().Ticks -eq [long]$r.start_ticks) { $p }
}

# Live processes of one run: its helper, its recorded dock, and any dock of our exe started after the helper
# (covers a helper stopped between Start-Process and writing dock.json).
function Get-RunProcs([string]$runDir) {
    $helperFile = Join-Path $runDir 'helper.json'
    $procs = @(Get-Recorded $helperFile) + @(Get-Recorded (Join-Path $runDir 'dock.json'))
    if (Test-Path $helperFile) {
        $since = [long](Get-Content $helperFile -Raw | ConvertFrom-Json).start_ticks
        $procs += @(Get-Process rdock -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $Exe -and $_.StartTime.ToUniversalTime().Ticks -ge $since })
    }
    $procs | Where-Object { $_ } | Sort-Object Id -Unique
}

function Get-TaskState([string]$task) { (Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue).State }

# Returns $true when the task is not running and no helper/dock of the run is alive.
function Stop-Run([string]$runDir, [string]$task) {
    if (Get-TaskState $task) { schtasks /end /tn $task 2>&1 | Out-Null }
    foreach ($p in @(Get-RunProcs $runDir)) { "stopping pid $($p.Id) ($($p.ProcessName))"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 15) {
        $alive = @(Get-RunProcs $runDir)
        if ($alive.Count -eq 0 -and (Get-TaskState $task) -ne 'Running') { return $true }
        Start-Sleep -Milliseconds 500
    }
    "could not confirm exit: task=$(Get-TaskState $task) alive=$(@(Get-RunProcs $runDir) | ForEach-Object { $_.Id })"
    $false
}

function Remove-OurLease {
    if ((Test-Path $Lease) -and ((Get-Content $Lease -Raw) -split '\s+')[0] -eq $LeaseOwner) { Remove-Item $Lease; "released lease $Lease" }
}

switch ($Action) {
    'doctor' {
        $cs = Get-ConsoleState
        $buildInfo = Join-Path $Root 'stage\build-info.txt'
        [pscustomobject]@{
            console           = $cs
            console_usable    = ($cs.state -eq 'Active' -and -not $cs.logonui_in_console)
            desktop_lease     = if (Test-Path $Lease) { Get-Content $Lease -Raw } else { 'free' }
            windows_head      = (git -C $Checkout rev-parse HEAD 2>$null)
            windows_dirty     = @(git -C $Checkout --no-optional-locks status --porcelain 2>$null)
            staged_source     = if (Test-Path $buildInfo) { (Get-Content $buildInfo) } else { 'nothing staged' }
            built_exe         = if (Test-Path $Exe) { $i = Get-Item $Exe; [pscustomobject]@{ path = $Exe; mtime = $i.LastWriteTime.ToString('o'); sha256 = (Get-FileHash $Exe).Hash } } else { 'missing: run build' }
            user_rdock        = @(Get-Process rdock -ErrorAction SilentlyContinue | ForEach-Object { "pid=$($_.Id) session=$($_.SessionId) path=$($_.Path)" })
            our_live_procs    = @(Get-ChildItem (Join-Path $Root 'runs') -Directory -ErrorAction SilentlyContinue | ForEach-Object { Get-RunProcs $_.FullName } | ForEach-Object { "pid=$($_.Id) $($_.ProcessName)" })
            leftover_tasks    = @(Get-ScheduledTask -TaskName 'verify-rdock-*' -ErrorAction SilentlyContinue | ForEach-Object { "$($_.TaskName) $($_.State)" })
        } | ConvertTo-Json -Depth 4
    }
    'build' {
        # The rustup proxy in %USERPROFILE%\scoop\...\.cargo\bin does not start from an ssh session; call the toolchain directly.
        $tc = Get-ChildItem (Join-Path $env:RUSTUP_HOME 'toolchains') -Directory -Filter 'stable-x86_64-pc-windows-msvc' | Select-Object -First 1
        if (-not $tc) { throw "no stable-x86_64-pc-windows-msvc toolchain under $env:RUSTUP_HOME" }
        $env:PATH = "$($tc.FullName)\bin;$env:PATH"; $env:RUSTC = "$($tc.FullName)\bin\rustc.exe"
        $env:CARGO_TARGET_DIR = Join-Path $Checkout 'target'  # the checkout's own target\; the triple subdir keeps target\release\rdock.exe untouched
        Push-Location (Join-Path $Root 'stage\src')
        try { & "$($tc.FullName)\bin\cargo.exe" build --release --locked --target x86_64-pc-windows-msvc 2>&1 | ForEach-Object { "$_" } }
        finally { Pop-Location }
        if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
        $i = Get-Item $Exe
        "built $Exe mtime=$($i.LastWriteTime.ToString('o')) sha256=$((Get-FileHash $Exe).Hash)"
    }
    'drive' {
        if (-not $RunId) { throw '-RunId required' }
        if (-not (Test-Path $Exe)) { throw "missing $Exe; run build first" }
        $cs = Get-ConsoleState
        if ($cs.state -ne 'Active' -or $cs.logonui_in_console) { throw "console session not usable (locked or no user): $($cs | ConvertTo-Json -Compress)" }
        $runDir = Join-Path $Root "runs\$RunId"
        New-Item -ItemType Directory -Force $runDir | Out-Null
        $deadline = (Get-Date).AddMinutes($LeaseWaitMinutes)
        while ($true) {
            try { New-Item -ItemType File -Path $Lease -Value "$LeaseOwner $(Get-Date -Format o)" -ErrorAction Stop | Out-Null; break }
            catch {
                if ((Get-Date) -gt $deadline) { throw "desktop lease held by: $(Get-Content $Lease -Raw -ErrorAction SilentlyContinue)" }
                "waiting for desktop lease held by: $(Get-Content $Lease -Raw -ErrorAction SilentlyContinue)"; Start-Sleep -Seconds 60
            }
        }
        "lease taken: $(Get-Content $Lease -Raw)"
        $pwsh = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\pwsh.exe'
        if (-not (Test-Path $pwsh)) { $pwsh = (Get-Command pwsh).Source }
        $script = Join-Path $Root 'stage\scripts\rdock-console.ps1'
        @{ feature = $Feature; checkout = $Checkout; hold_seconds = $HoldSeconds } | ConvertTo-Json | Set-Content -Encoding utf8NoBOM (Join-Path $runDir 'params.json')
        $tr = "$pwsh -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File $script -RunId $RunId"  # schtasks /tr max 261 chars
        $task = "verify-rdock-$RunId"; $rc = 0
        try {
            $out = schtasks /create /tn $task /tr $tr /sc once /st 23:59 /it /ru ranmil /f 2>&1
            if ($LASTEXITCODE) { throw "schtasks /create failed ($LASTEXITCODE): $out" }
            schtasks /run /tn $task | Out-Null
            $done = Join-Path $runDir 'done.json'
            $sw = [Diagnostics.Stopwatch]::StartNew()
            while (-not (Test-Path $done) -and $sw.Elapsed.TotalSeconds -lt $DriveTimeoutSeconds) { Start-Sleep -Seconds 1 }
            if (Test-Path $done) {
                Start-Sleep -Seconds 1  # let the transcript close
                Get-Content $done -Raw
                if (-not ((Get-Content $done -Raw | ConvertFrom-Json).pass)) { $rc = 1 }
            } else { "TIMEOUT: no done.json after ${DriveTimeoutSeconds}s; stopping the run (see $runDir\console.log)"; $rc = 2 }
        }
        finally {
            $stopped = $false
            Stop-Run $runDir $task | ForEach-Object { if ($_ -is [bool]) { $stopped = $_ } else { $_ } }
            if ($stopped) {
                if (Get-TaskState $task) { schtasks /delete /tn $task /f 2>&1 | Out-Null }
                "task deleted: $(-not (Get-TaskState $task)); run processes alive: $(@(Get-RunProcs $runDir).Count)"
                Remove-OurLease
            } else { "KEEPING LEASE and task ${task}: helper or dock exit not confirmed"; $rc = 3 }
        }
        exit $rc
    }
    'cleanup' {
        $ok = $true
        $runs = @(Get-ChildItem (Join-Path $Root 'runs') -Directory -ErrorAction SilentlyContinue)
        $tasks = @(Get-ScheduledTask -TaskName 'verify-rdock-*' -ErrorAction SilentlyContinue | ForEach-Object TaskName)
        foreach ($name in @($runs.Name) + @($tasks -replace '^verify-rdock-', '') | Sort-Object -Unique) {
            $stopped = $false
            Stop-Run (Join-Path $Root "runs\$name") "verify-rdock-$name" | ForEach-Object { if ($_ -is [bool]) { $stopped = $_ } else { $_ } }
            if (-not $stopped) { $ok = $false; continue }
            if (Get-TaskState "verify-rdock-$name") { schtasks /delete /tn "verify-rdock-$name" /f | Out-Null; "deleted task verify-rdock-$name" }
        }
        if (-not $ok) { "KEEPING LEASE and ${Root}: some helper or dock exit not confirmed"; exit 3 }
        Remove-OurLease
        if (Test-Path $Root) { Remove-Item -Recurse -Force $Root; "removed $Root" }
        "user rdock untouched: $(@(Get-Process rdock -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id) $($_.Path)" }) -join ', ')"
    }
}
