#Requires -Version 5.1
<#
  GlassDeck PC server.
  Listens on the LAN for the GlassDeck tablet app and runs what its buttons ask
  for: open / close / restart / uninstall apps, put windows on a chosen monitor,
  read temperatures and fans, switch fan profiles, set RGB colour, media keys
  and power.

  Run once as admin:  install.ps1   (opens the port, starts this at log-on)
  Or by hand:         powershell -ExecutionPolicy Bypass -File GlassDeck.ps1
#>
param(
    [string]$ConfigPath = (Join-Path $PSScriptRoot 'config.json'),
    [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
# names start.cmd's window, so the Displays page's Close all leaves it open
try { $Host.UI.RawUI.WindowTitle = 'GlassDeck' } catch { }
$Version = '0.2.0'

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Native.cs') -ReferencedAssemblies System.Drawing -IgnoreWarnings
Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Audio.cs'), (Join-Path $PSScriptRoot 'GlassDeck.Mix.cs') -IgnoreWarnings
Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Rgb.cs'), (Join-Path $PSScriptRoot 'GlassDeck.Lights.cs') -IgnoreWarnings
Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Display.cs'), (Join-Path $PSScriptRoot 'GlassDeck.DisplayInput.cs'), (Join-Path $PSScriptRoot 'GlassDeck.VirtualMonitor.cs') -ReferencedAssemblies System.Core, System.Runtime.Serialization, System.Xml -IgnoreWarnings
Add-Type -AssemblyName Microsoft.VisualBasic
[GlassDeckNative]::MakeDpiAware()
. (Join-Path $PSScriptRoot 'GlassDeck.Rgb.ps1')

# ------------------------------------------------------------------ config
function New-Pin {
    $bytes = New-Object byte[] 4
    [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    '{0:D6}' -f ([BitConverter]::ToUInt32($bytes, 0) % 1000000)
}

function New-Secret([int]$bytes) {
    $b = New-Object byte[] $bytes
    [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b)
    -join ($b | ForEach-Object { $_.ToString('x2') })
}

# The tablet asks "are you my PC?" with a random nonce before it sends the PIN.
# Only this PC knows pairKey (the tablet gets it once, with the PIN, from /pair).
function Get-Proof([string]$nonce) {
    $mac = [System.Security.Cryptography.HMACSHA256]::new([Text.Encoding]::UTF8.GetBytes([string]$script:Config.pairKey))
    try { -join ($mac.ComputeHash([Text.Encoding]::UTF8.GetBytes("glassdeck:$nonce")) | ForEach-Object { $_.ToString('x2') }) }
    finally { $mac.Dispose() }
}

function Save-Config {
    ConvertTo-Json -InputObject $script:Config -Depth 20 | Set-Content -Path $ConfigPath -Encoding UTF8
}

function Read-Config {
    if (-not (Test-Path $ConfigPath)) {
        Copy-Item (Join-Path $PSScriptRoot 'config.default.json') $ConfigPath
    }
    $script:Config = Get-Content $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
    # pages added in later versions show up once in an existing layout
    if (-not @($script:Config.pages | Where-Object { $_.kind -eq 'sound' }).Count -and -not $script:Config.PSObject.Properties['soundPageAdded']) {
        $script:Config.pages = @($script:Config.pages) + [pscustomobject]@{ id = 'sound'; title = 'Sound'; kind = 'sound' }
        $script:Config | Add-Member -NotePropertyName soundPageAdded -NotePropertyValue $true
        Save-Config
    }
    if (-not $script:Config.pin) {
        $script:Config.pin = New-Pin
        Save-Config
    }
    # a permanent identity, so the tablet finds this PC again if its address changes
    foreach ($k in 'pcId', 'pairKey') {
        if (-not $script:Config.PSObject.Properties[$k] -or -not $script:Config.$k) {
            $script:Config | Add-Member -NotePropertyName $k -NotePropertyValue (New-Secret $(if ($k -eq 'pcId') { 8 } else { 32 })) -Force
            Save-Config
        }
    }
}

function Find-Tile([string]$id) {
    foreach ($page in $script:Config.pages) {
        foreach ($t in $page.tiles) { if ($t -and $t.id -eq $id) { return $t } }
    }
    $null
}

# ---------------------------------------------------------- installed apps
$script:AppsCache = $null
$script:AppsCacheAt = [datetime]::MinValue

function Get-InstalledApps {
    if ($script:AppsCache -and ((Get-Date) - $script:AppsCacheAt).TotalSeconds -lt 60) { return $script:AppsCache }
    if (-not (Get-Command Get-StartApps -ErrorAction SilentlyContinue)) { return @() }
    $script:AppsCache = @(Get-StartApps | Where-Object { $_.Name -and $_.AppID } |
        Sort-Object Name -Unique | ForEach-Object { [pscustomobject]@{ name = $_.Name; id = $_.AppID } })
    $script:AppsCacheAt = Get-Date
    $script:AppsCache
}

$script:ResolveCache = @{}
$script:ResolveCacheAt = [datetime]::MinValue

function Resolve-AppId($tile) {
    if ($tile.appId) { return $tile.appId }
    if (-not $tile.app) { return $null }
    $apps = Get-InstalledApps
    if ($script:ResolveCacheAt -ne $script:AppsCacheAt) { $script:ResolveCache = @{}; $script:ResolveCacheAt = $script:AppsCacheAt }
    if ($script:ResolveCache.ContainsKey($tile.app)) { return $script:ResolveCache[$tile.app] }
    $hit = $apps | Where-Object { $_.name -eq $tile.app } | Select-Object -First 1
    if (-not $hit) { $hit = $apps | Where-Object { $_.name -like "$($tile.app)*" } | Select-Object -First 1 }
    $id = if ($hit) { $hit.id } else { $null }
    $script:ResolveCache[$tile.app] = $id
    $id
}

function Get-ProcessNames($tile) {
    $names = @()
    if ($tile.process) { $names += @($tile.process) }
    # Desktop apps' Start-menu ids end in their exe, which names the process.
    $id = Resolve-AppId $tile
    if ($id -and $id -match '\.exe$') {
        $names += [IO.Path]::GetFileNameWithoutExtension($id)
    }
    @($names | Where-Object { $_ } | Select-Object -Unique)
}

function Get-TileProcesses($tile) {
    $names = Get-ProcessNames $tile
    if (-not $names.Count) { return @() }
    @(Get-Process -Name $names -ErrorAction SilentlyContinue)
}

# ---------------------------------------------------------------- monitors
function Get-Monitors {
    $screens = @([System.Windows.Forms.Screen]::AllScreens | Sort-Object { $_.Bounds.X }, { $_.Bounds.Y })
    $sides = @(switch ($screens.Count) {
        1 { @('Main') }
        2 { @('Left', 'Right') }
        3 { @('Left', 'Middle', 'Right') }
        default { }
    })
    $i = 0
    @($screens | ForEach-Object {
        $b = $_.Bounds; $w = $_.WorkingArea
        $portrait = $b.Height -gt $b.Width
        $side = if ($sides.Count) { $sides[$i] } else { "Display $($i + 1)" }
        $i++
        [pscustomobject]@{
            index    = $i
            name     = $side
            portrait = $portrait
            primary  = $_.Primary
            x        = $b.X; y = $b.Y
            width    = $b.Width; height = $b.Height
            work     = [ordered]@{ x = $w.X; y = $w.Y; width = $w.Width; height = $w.Height }
            area     = $w
        }
    })
}

function Get-MonitorsPublic { @(Get-Monitors | Select-Object index, name, portrait, primary, x, y, width, height, work) }

function Get-TileWindow($tile) {
    $procs = Get-TileProcesses $tile
    if (-not $procs.Count) { return [IntPtr]::Zero }
    $wins = [GlassDeckNative]::WindowsOf([int[]]@($procs | ForEach-Object { $_.Id }))
    if ($wins.Length) { $wins[0] } else { [IntPtr]::Zero }
}

function Move-WindowToMonitor([IntPtr]$hwnd, [int]$monitor) {
    $m = Get-Monitors | Where-Object { $_.index -eq $monitor } | Select-Object -First 1
    if (-not $m) { throw "There is no display $monitor." }
    $a = $m.area
    [GlassDeckNative]::MoveToArea($hwnd, $a.X, $a.Y, $a.Width, $a.Height) | Out-Null
}

# Waits for the app's window after launch: its own process window if we know
# the process, otherwise whatever new window takes the foreground.
function Wait-LaunchedWindow($tile, [IntPtr]$before, [int]$timeoutMs = 9000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        Start-Sleep -Milliseconds 250
        $h = Get-TileWindow $tile
        if ($h -ne [IntPtr]::Zero) { return $h }
        $fg = [GlassDeckNative]::GetForegroundWindow()
        if ($fg -ne [IntPtr]::Zero -and $fg -ne $before) { return $fg }
    }
    [IntPtr]::Zero
}

# ------------------------------------------------------------ app actions
function Open-Tile($tile, [int]$monitor = 0) {
    $before = [GlassDeckNative]::GetForegroundWindow()
    $existing = Get-TileWindow $tile
    $appId = Resolve-AppId $tile
    if ($appId) {
        Start-Process -FilePath 'explorer.exe' -ArgumentList "shell:AppsFolder\$appId"
    } elseif ($tile.open) {
        Start-Process -FilePath $tile.open
    } else {
        throw "$($tile.name) isn't installed on this PC."
    }
    if ($monitor -gt 0) {
        $h = $existing
        if ($h -eq [IntPtr]::Zero) { $h = Wait-LaunchedWindow $tile $before }
        if ($h -eq [IntPtr]::Zero) { throw "Opened, but couldn't find its window to move." }
        Move-WindowToMonitor $h $monitor
    }
}

function Close-Tile($tile, [switch]$Force) {
    $procs = Get-TileProcesses $tile
    if (-not (Get-ProcessNames $tile).Count) { throw "$($tile.name) opens in the browser, so there's nothing to close." }
    if (-not $procs.Count) { return }
    if ($Force) { $procs | Stop-Process -Force -ErrorAction SilentlyContinue; return }
    foreach ($p in $procs) { try { [void]$p.CloseMainWindow() } catch { } }
}

function Restart-Tile($tile) {
    Close-Tile $tile
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-TileProcesses $tile).Count -and $sw.ElapsedMilliseconds -lt 5000) { Start-Sleep -Milliseconds 250 }
    if ((Get-TileProcesses $tile).Count) { Close-Tile $tile -Force; Start-Sleep -Milliseconds 800 }
    Open-Tile $tile
}

# Starts the app's own uninstaller on the PC (it shows its own prompts there).
function Uninstall-Tile($tile) {
    $name = if ($tile.app) { $tile.app } else { $tile.name }
    $keys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
    $entries = @(Get-ItemProperty $keys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -and $_.UninstallString })
    $hit = $entries | Where-Object { $_.DisplayName -eq $name } | Select-Object -First 1
    if (-not $hit) { $hit = $entries | Where-Object { $_.DisplayName -like "$name*" } | Select-Object -First 1 }
    if ($hit) {
        Start-Process -FilePath 'cmd.exe' -ArgumentList ('/s /c "' + $hit.UninstallString + '"') -WindowStyle Hidden
        return "Uninstaller for $($hit.DisplayName) is open on the PC."
    }
    Start-Process 'ms-settings:appsfeatures'
    "Opened Installed apps on the PC. Pick $name there."
}

function Invoke-TileAction([string]$id, [string]$action, [int]$monitor) {
    $tile = Find-Tile $id
    if (-not $tile) { throw "Unknown button." }
    switch ($action) {
        'open'      { Open-Tile $tile $monitor; return 'Opened' }
        'move'      {
            $h = Get-TileWindow $tile
            if ($h -eq [IntPtr]::Zero) { throw "$($tile.name) isn't open." }
            Move-WindowToMonitor $h $monitor; return "Moved to display $monitor"
        }
        'close'     { Close-Tile $tile; return 'Closing' }
        'kill'      { Close-Tile $tile -Force; return 'Force quit' }
        'restart'   { Restart-Tile $tile; return 'Restarted' }
        'uninstall' { return (Uninstall-Tile $tile) }
        default     { throw "Unknown action '$action'." }
    }
}

# ------------------------------------------------------- window manager
$script:Skip = @('Program Manager', 'Windows Input Experience', 'Microsoft Text Input Application')

function Get-Windows {
    $mons = Get-Monitors
    $names = @{}
    Get-Process | ForEach-Object { $names[$_.Id] = $_.ProcessName }
    $wins = @([GlassDeckNative]::AllWindows() | Where-Object { $script:Skip -notcontains $_.Title -and $_.Pid -ne $PID } | ForEach-Object {
        $cx = $_.X + $_.W / 2; $cy = $_.Y + $_.H / 2
        $mon = $mons | Where-Object { $cx -ge $_.x -and $cx -lt $_.x + $_.width -and $cy -ge $_.y -and $cy -lt $_.y + $_.height } | Select-Object -First 1
        if (-not $mon) { $mon = $mons | Where-Object primary | Select-Object -First 1 }
        [ordered]@{
            id      = [string]$_.Handle
            title   = $_.Title
            process = $names[$_.Pid]
            x = $_.X; y = $_.Y; width = $_.W; height = $_.H
            max = $_.Max; min = $_.Min
            monitor = $mon.index
        }
    })
    [ordered]@{ monitors = @(Get-MonitorsPublic); windows = $wins }
}

# Close all on the Displays page: every window it shows, asked politely (WM_CLOSE),
# so apps with unsaved work ask on the PC. GlassDeck and its helpers stay open.
$script:KeepOpen = @('LibreHardwareMonitor', 'OpenRGB', 'FanControl')
function Close-AllWindows([string[]]$only) {
    $n = 0
    foreach ($w in @((Get-Windows).windows)) {
        if ($script:KeepOpen -contains $w.process -or $w.title -match 'GlassDeck') { continue }
        if ($only -and $only -notcontains $w.process) { continue }
        if ([GlassDeckNative]::CloseWindow([long]$w.id)) { $n++ }
    }
    $n
}

# zone: full, left, right, top, bottom, tl, tr, bl, br, move (fx/fy = where
# in the monitor the window's centre should go, 0..1)
function Set-WindowZone([string]$id, [string]$op, [int]$monitor, [string]$zone, [double]$fx, [double]$fy) {
    $win = [GlassDeckNative]::AllWindows() | Where-Object { [string]$_.Handle -eq $id } | Select-Object -First 1
    if (-not $win) { throw "That window has closed." }
    $h = [long]$id
    switch ($op) {
        'focus'    { [GlassDeckNative]::FocusHandle($h); return '' }
        'minimize' { [void][GlassDeckNative]::Minimize($h); return 'Minimised' }
        'close'    { [void][GlassDeckNative]::CloseWindow($h); return 'Closing window' }
    }
    $m = Get-Monitors | Where-Object { $_.index -eq $monitor } | Select-Object -First 1
    if (-not $m) { throw "There is no display $monitor." }
    $a = $m.area
    $x = $a.X; $y = $a.Y; $w = $a.Width; $hh = $a.Height
    $hw = [math]::Floor($w / 2); $hh2 = [math]::Floor($hh / 2)
    $max = $false
    switch ($zone) {
        'full'   { $max = $true }
        'left'   { $w = $hw }
        'right'  { $x += $hw; $w -= $hw }
        'top'    { $hh = $hh2 }
        'bottom' { $y += $hh2; $hh -= $hh2 }
        'tl'     { $w = $hw; $hh = $hh2 }
        'tr'     { $x += $hw; $w -= $hw; $hh = $hh2 }
        'bl'     { $y += $hh2; $w = $hw; $hh -= $hh2 }
        'br'     { $x += $hw; $y += $hh2; $w -= $hw; $hh -= $hh2 }
        'move'   {
            $nw = [math]::Min($win.W, $a.Width); $nh = [math]::Min($win.H, $a.Height)
            if ($win.Max) { $nw = [math]::Floor($a.Width * 0.7); $nh = [math]::Floor($a.Height * 0.7) }
            $x = [int]($a.X + $fx * $a.Width - $nw / 2); $y = [int]($a.Y + $fy * $a.Height - $nh / 2)
            $x = [math]::Max($a.X, [math]::Min($x, $a.X + $a.Width - $nw))
            $y = [math]::Max($a.Y, [math]::Min($y, $a.Y + $a.Height - $nh))
            $w = $nw; $hh = $nh
        }
        default  { throw "Unknown zone '$zone'." }
    }
    [void][GlassDeckNative]::Snap($h, $x, $y, $w, $hh, $max)
    ''
}

# ---------------------------------------------------------------- sensors
$script:Sensors = $null
$script:SensorsAt = [datetime]::MinValue
$script:SensorFlat = @()

# First matching LibreHardwareMonitor sensor value. $pattern matches the
# SensorId (e.g. /amdcpu/0/temperature/2), $prefer the sensor names in order.
function Pick($pattern, $prefer = @(), [switch]$Average) {
    $cand = @($script:SensorFlat | Where-Object { $_.SensorId -match $pattern })
    if ($Average) {
        $vals = @($cand | Where-Object { $_.Text -match ($prefer -join '|') } | ForEach-Object { ConvertTo-Number $_.Value } | Where-Object { $null -ne $_ })
        if ($vals.Count) { return [math]::Round(($vals | Measure-Object -Average).Average, 0) }
        return $null
    }
    foreach ($p in $prefer) {
        $hit = $cand | Where-Object { $_.Text -match $p } | Select-Object -First 1
        if ($hit) { return (ConvertTo-Number $hit.Value) }
    }
    if ($cand.Count) { return (ConvertTo-Number $cand[0].Value) }
    $null
}

function ConvertTo-Number([string]$s) {
    if (-not $s) { return $null }
    $m = [regex]::Match($s, '-?\d+(?:[.,]\d+)?')
    if (-not $m.Success) { return $null }
    [double]::Parse($m.Value.Replace(',', '.'), [Globalization.CultureInfo]::InvariantCulture)
}

function Get-Sensors {
    if ($script:Sensors -and ((Get-Date) - $script:SensorsAt).TotalMilliseconds -lt 1500) { return $script:Sensors }
    $out = [ordered]@{ ok = $false; cpuTemp = $null; gpuTemp = $null; cpuLoad = $null; gpuLoad = $null; ram = $null; fans = @() }
    try {
        $req = [Net.HttpWebRequest]::Create($script:Config.controls.sensorsUrl)
        $req.Timeout = 800
        $resp = $req.GetResponse()
        $json = (New-Object IO.StreamReader($resp.GetResponseStream())).ReadToEnd()
        $resp.Close()
        $root = $json | ConvertFrom-Json

        $flat = New-Object System.Collections.ArrayList
        $stack = New-Object System.Collections.Stack
        $stack.Push($root)
        while ($stack.Count) {
            $n = $stack.Pop()
            if ($n.SensorId) { [void]$flat.Add($n) }
            foreach ($c in @($n.Children)) { if ($c) { $stack.Push($c) } }
        }
        $script:SensorFlat = $flat

        $out.cpuTemp = Pick '/(amd|intel)cpu/\d+/temperature/' @('Package', 'Tctl', 'Tdie', 'Core \(Tctl')
        $out.gpuTemp = Pick '/gpu-[a-z]+/\d+/temperature/' @('^GPU Core$', 'Core')
        $out.cpuLoad = Pick '/(amd|intel)cpu/\d+/load/' @('CPU Total', 'Total')
        $out.gpuLoad = Pick '/gpu-[a-z]+/\d+/load/' @('^GPU Core$', 'Core')
        $out.ram     = Pick '/ram/load/' @('^Memory$')
        $out.fans = @($flat | Where-Object { $_.SensorId -match '/fan/' -and $_.Value -match 'RPM' } | ForEach-Object {
            [pscustomobject]@{ name = $_.Text; rpm = [int](ConvertTo-Number $_.Value) }
        } | Where-Object { $_.rpm -gt 0 } | Select-Object -First 6)
        # Fan headers we can drive (motherboard and AIO, not the graphics card,
        # which runs its own fans). Each control pairs with the fan of the same index.
        $out.controls = @($flat | Where-Object { $_.SensorId -match '/control/\d+$' -and $_.SensorId -notmatch '^/gpu' } | ForEach-Object {
            $fanId = $_.SensorId -replace '/control/', '/fan/'
            $fan = $flat | Where-Object { $_.SensorId -eq $fanId } | Select-Object -First 1
            [pscustomobject]@{
                id   = $_.SensorId
                name = if ($fan) { $fan.Text } else { $_.Text }
                pct  = ConvertTo-Number $_.Value
                rpm  = if ($fan) { [int](ConvertTo-Number $fan.Value) } else { $null }
            }
        })
        $liq = $flat | Where-Object { $_.SensorId -match '/temperature/' -and $_.Text -match 'liquid|coolant|water' } | Select-Object -First 1
        $out.liquidTemp = if ($liq) { ConvertTo-Number $liq.Value } else { $null }
        $out.ok = $true
    } catch {
        $out.error = 'Start LibreHardwareMonitor with its Remote Web Server on (port 8085).'
    }
    $script:Sensors = $out
    $script:SensorsAt = Get-Date
    $out
}

# ---------------------------------------------------------------- cooling
# Fans and the AIO pump are driven through LibreHardwareMonitor's web server
# (bound to localhost by install.ps1), the way GIGABYTE Control Center's
# Smart Fan would. 'auto' hands a header back to the BIOS curve, and nothing
# is touched until a mode is picked on the tablet.
$script:CoolAt = [datetime]::MinValue
$script:CoolLast = @{}      # control id -> % we last set
$script:CoolError = $null
$script:PumpGuess = $null
$script:Curves = @{         # hottest of CPU/GPU in °C -> fan %
    quiet    = @(@(40, 30), @(60, 38), @(72, 55), @(80, 80), @(85, 100))
    balanced = @(@(40, 38), @(60, 50), @(72, 70), @(80, 90), @(85, 100))
    turbo    = @(@(40, 60), @(60, 75), @(70, 100))
}
$script:PumpPct = @{ quiet = 60; standard = 80; max = 100 }
$FanFloor = 20              # never slower than this, whatever the curve says
$HotLimit = 85              # at or above this, every fan goes straight to 100 %

function Get-CoolingConfig {
    $c = $script:Config.controls
    if (-not $c.PSObject.Properties['cooling']) { $c | Add-Member -NotePropertyName cooling -NotePropertyValue ([pscustomobject]@{}) }
    $k = $c.cooling
    if (-not $k.PSObject.Properties['fanMode'])  { $k | Add-Member -NotePropertyName fanMode -NotePropertyValue 'auto' }
    if (-not $k.PSObject.Properties['pumpMode']) { $k | Add-Member -NotePropertyName pumpMode -NotePropertyValue 'auto' }
    if (-not $k.PSObject.Properties['pumpIds'])  { $k | Add-Member -NotePropertyName pumpIds -NotePropertyValue @() }
    $k
}

$script:CoolWrote = @{}     # control id -> list of [time, %] we wrote lately
$script:CoolDrift = @{}     # control id -> readings in a row that weren't ours
$script:CoolNote = $null    # what the tablet should be told, e.g. GCC took over
$script:CoolNoteAt = [datetime]::MinValue

# What 'auto' means on this PC: the board maker's own fan curves (on a
# GIGABYTE board, the ones set in Control Center's Smart Fan or the BIOS).
$script:Board = try { Get-CimInstance Win32_BaseBoard -ErrorAction Stop | Select-Object -First 1 } catch { $null }
$script:AutoName = if ($script:Board -and $script:Board.Manufacturer -match 'gigabyte') { 'GIGABYTE' } else { 'BIOS' }

# A fan mode's curve: the one edited on the tablet (saved in config.json),
# otherwise the built-in one.
function Get-FanProfile([string]$id) {
    @($script:Config.controls.fanProfiles) | Where-Object { $_.id -eq $id } | Select-Object -First 1
}
function Get-Curve([string]$id) {
    $p = Get-FanProfile $id
    if ($p -and $p.PSObject.Properties['points'] -and @($p.points).Count -ge 2) { return @($p.points | ForEach-Object { , @([double]$_[0], [double]$_[1]) }) }
    $script:Curves[$id]
}
function Get-CurveSource([string]$id) {
    $p = Get-FanProfile $id
    if ($p -and $p.PSObject.Properties['source'] -and $p.source -in @('cpu', 'gpu', 'max')) { return $p.source }
    'max'
}

function Get-CurvePct($points, [double]$t) {
    if ($t -le $points[0][0]) { return $points[0][1] }
    for ($i = 1; $i -lt $points.Count; $i++) {
        if ($t -le $points[$i][0]) {
            $a = $points[$i - 1]; $b = $points[$i]
            return $a[1] + ($b[1] - $a[1]) * ($t - $a[0]) / ($b[0] - $a[0])
        }
    }
    $points[$points.Count - 1][1]
}

# Which headers drive the AIO pump: the one picked on the tablet, otherwise a
# guess made while the BIOS is in charge (named like a pump, or spinning
# faster than case fans do).
function Get-PumpIds($controls) {
    $chosen = @((Get-CoolingConfig).pumpIds | Where-Object { $_ })
    if ($chosen.Count) { return @($controls | Where-Object { $chosen -contains $_.id } | ForEach-Object { $_.id }) }
    if ($null -eq $script:PumpGuess -or $script:CoolLast.Count -eq 0) {
        $script:PumpGuess = @($controls | Where-Object { $_.name -match 'pump|aio|opt|liquid|water' -or ($_.rpm -ge 2200) } | ForEach-Object { $_.id })
    }
    @($script:PumpGuess | Where-Object { $id = $_; $controls | Where-Object { $_.id -eq $id } })
}

function Set-LhmControl([string]$id, $value) {
    $base = $script:Config.controls.sensorsUrl -replace '/data\.json$', ''
    $v = if ($null -eq $value) { 'null' } else { [string][int]$value }
    $req = [Net.HttpWebRequest]::Create("$base/Sensor?action=Set&id=$([uri]::EscapeDataString($id))&value=$v")
    $req.Method = 'POST'; $req.ContentLength = 0; $req.Timeout = 1500
    $resp = $req.GetResponse()
    $body = (New-Object IO.StreamReader($resp.GetResponseStream())).ReadToEnd()
    $resp.Close()
    if ($body -match '"result"\s*:\s*"fail"') { throw "LibreHardwareMonitor wouldn't set $id." }
}

function Update-Cooling([switch]$Force) {
    Receive-HeatGuard
    if (-not $Force -and ((Get-Date) - $script:CoolAt).TotalSeconds -lt 2) { return }
    $script:CoolAt = Get-Date
    Watch-FanChip
    $cool = Get-CoolingConfig
    if ($cool.fanMode -eq 'auto' -and $cool.pumpMode -eq 'auto' -and $script:CoolLast.Count -eq 0) { return }
    $s = Get-Sensors
    if (-not $s.ok) { return }
    $ctrls = @($s.controls | Where-Object { $_ })
    $pumps = @(Get-PumpIds $ctrls)
    Clear-CoolingAfterReset
    # until the pump's header is confirmed, CPU headers (where pumps usually
    # sit) never drop below half speed, in case the pump is on one
    $confirmed = @($cool.pumpIds | Where-Object { $_ }).Count -gt 0
    $temps = @(@($s.cpuTemp, $s.gpuTemp) | Where-Object { $null -ne $_ })
    $hottest = if ($temps.Count) { ($temps | Measure-Object -Maximum).Maximum } else { $null }
    $src = Get-CurveSource $cool.fanMode
    $t = switch ($src) { 'cpu' { $s.cpuTemp } 'gpu' { $s.gpuTemp } default { $hottest } }
    if ($null -eq $t) { $t = $hottest }
    $script:CoolError = $null

    # Someone else (GIGABYTE Control Center applying a profile) changed a fan
    # we're driving: step back to the board's curves instead of fighting it.
    foreach ($c in $ctrls) {
        if (-not $script:CoolLast.ContainsKey($c.id) -or $null -eq $c.pct) { continue }
        # ours if it's near what we last set, or anything we set in the last
        # 6 s (LibreHardwareMonitor reads the chip a moment behind)
        $recent = @($script:CoolWrote[$c.id] | Where-Object { $_ -and ((Get-Date) - $_[0]).TotalSeconds -lt 6 } | ForEach-Object { $_[1] })
        $ours = @(@($script:CoolLast[$c.id]) + $recent | Where-Object { [math]::Abs($c.pct - $_) -le 8 }).Count -gt 0
        if ($ours) { $script:CoolDrift[$c.id] = 0; continue }
        $script:CoolDrift[$c.id] = 1 + [int]$script:CoolDrift[$c.id]
        if ($script:CoolDrift[$c.id] -lt 2) { continue }
        $isPump = $pumps -contains $c.id
        if ($isPump) { $cool.pumpMode = 'auto' } else { $cool.fanMode = 'auto' }
        Save-Config
        # let go without resetting: the new settings are someone else's now
        foreach ($o in $ctrls) {
            if (($pumps -contains $o.id) -eq $isPump) { [void]$script:CoolLast.Remove($o.id); $script:CoolDrift[$o.id] = 0 }
        }
        $what = if ($isPump) { 'the pump' } else { 'the fans' }
        $script:CoolNote = "Something else changed $what (GIGABYTE Control Center?), so the tablet handed them back to $($script:AutoName)."
        $script:CoolNoteAt = Get-Date
    }

    foreach ($c in $ctrls) {
        $isPump = $pumps -contains $c.id
        $mode = if ($isPump) { $cool.pumpMode } else { $cool.fanMode }
        if (-not $mode -or $mode -eq 'auto') {
            $script:CoolNudge.Remove($c.id)
            if ($script:CoolLast.ContainsKey($c.id)) {
                try { Set-LhmControl $c.id $null } catch { $script:CoolError = $_.Exception.Message }
                $script:CoolLast.Remove($c.id)
            }
            continue
        }
        if ($isPump) {
            $want = $script:PumpPct[$mode]
            if (-not $want) { continue }
        } elseif ($null -eq $t) {
            $want = 70                                   # no temperature: play safe
        } elseif ($t -ge $HotLimit) {
            $want = 100
        } else {
            $curve = Get-Curve $mode
            if (-not $curve) { continue }
            $floor = if (-not $confirmed -and $c.name -match 'CPU') { 50 } else { $FanFloor }
            $want = [math]::Max($floor, (Get-CurvePct $curve $t))
            $prev = $script:CoolLast[$c.id]
            # ramp up quickly, settle down slowly, so the fans don't surge
            if ($null -ne $prev) { $want = if ($want -gt $prev) { [math]::Min($want, $prev + 15) } else { [math]::Max($want, $prev - 4) } }
        }
        $want = [int][math]::Round($want)
        if ($Force -or $script:CoolLast[$c.id] -ne $want) {
            try {
                Set-FanAgain $c.id $want
                Set-LhmControl $c.id $want
                $script:CoolNudge.Remove($c.id)
                $script:CoolLast[$c.id] = $want
                $script:CoolWrote[$c.id] = @(@($script:CoolWrote[$c.id] | Where-Object { $_ -and ((Get-Date) - $_[0]).TotalSeconds -lt 6 }) + , @((Get-Date), $want))
            } catch { $script:CoolError = $_.Exception.Message }
        }
    }
    Send-HeatGuard $pumps $src
}

function Reset-Cooling {
    $script:Guard.fans = @()
    Receive-HeatGuard
    foreach ($id in @($script:CoolLast.Keys)) { try { Set-LhmControl $id $null } catch { } }
    $script:CoolLast.Clear()
}

. (Join-Path $PSScriptRoot 'GlassDeck.HeatGuard.ps1')
. (Join-Path $PSScriptRoot 'GlassDeck.FanReset.ps1')

function Get-CoolingState {
    $cool = Get-CoolingConfig
    $s = Get-Sensors
    $ctrls = @($s.controls | Where-Object { $_ })
    $pumps = @(Get-PumpIds $ctrls)
    $p = $ctrls | Where-Object { $pumps -contains $_.id } | Select-Object -First 1
    [ordered]@{
        ok         = [bool]$s.ok
        fanMode    = $cool.fanMode
        pumpMode   = $cool.pumpMode
        pump       = if ($p) { [ordered]@{ id = $p.id; name = $p.name; rpm = $p.rpm; pct = $p.pct } } else { $null }
        pumpChosen = @($cool.pumpIds | Where-Object { $_ }).Count -gt 0
        liquidTemp = $s.liquidTemp
        headers    = @($ctrls | ForEach-Object { [ordered]@{ id = $_.id; name = $_.name; rpm = $_.rpm; pct = $_.pct; pump = ($pumps -contains $_.id) } })
        error      = $script:CoolError
        autoName   = $script:AutoName
        board      = if ($script:Board) { "$($script:Board.Manufacturer) $($script:Board.Product)".Trim() } else { $null }
        note       = if (((Get-Date) - $script:CoolNoteAt).TotalSeconds -lt 60) { $script:CoolNote } else { $null }
        noteAt     = if ($script:CoolNote) { $script:CoolNoteAt.ToString('o') } else { $null }
    }
}

# ------------------------------------------------------------------ sound
# The soundboard plays files from Music\GlassDeck Sounds through the PC's
# default playback device. Tao can drop files in there, or add them from
# the tablet (a sound website, a link, or a file on the tablet).
$SoundExts = @('.mp3', '.wav', '.wma', '.m4a')
$SoundMaxBytes = 8MB
$script:Playing = @{}       # file -> @{ alias; len }
$script:AliasN = 0

function Get-SoundFolder {
    $music = [Environment]::GetFolderPath('MyMusic')
    $dir = if ($music) { Join-Path $music 'GlassDeck Sounds' } else { Join-Path (Split-Path $PSScriptRoot -Parent) 'sounds' }
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    $dir
}

function Get-SoundConfig {
    $c = $script:Config
    if (-not $c.PSObject.Properties['soundboard']) {
        $c | Add-Member -NotePropertyName soundboard -NotePropertyValue ([pscustomobject]@{ volume = 80; items = @() })
    }
    Add-PadDefaults $c.soundboard
    $c.soundboard
}

# The pads in their saved order; files that appeared in the folder go last.
function Get-SoundItems {
    $dir = Get-SoundFolder
    $cfg = Get-SoundConfig
    $files = @(Get-ChildItem -LiteralPath $dir -File -ErrorAction SilentlyContinue | Where-Object { $SoundExts -contains $_.Extension.ToLower() })
    $names = @{}; foreach ($f in $files) { $names[$f.Name.ToLower()] = $f }
    $items = New-Object System.Collections.ArrayList
    $seen = @{}
    foreach ($it in @($cfg.items)) {
        if ($it -and $names.ContainsKey(([string]$it.file).ToLower()) -and -not $seen[([string]$it.file).ToLower()]) {
            if (-not $it.PSObject.Properties['color']) { $it | Add-Member -NotePropertyName color -NotePropertyValue '' }
            [void]$items.Add($it); $seen[([string]$it.file).ToLower()] = $true
        }
    }
    $changed = $items.Count -ne @($cfg.items).Count
    foreach ($f in $files | Sort-Object CreationTime) {
        if ($seen[$f.Name.ToLower()]) { continue }
        [void]$items.Add([pscustomobject]@{ file = $f.Name; name = [IO.Path]::GetFileNameWithoutExtension($f.Name); volume = 100; color = '' })
        $changed = $true
    }
    if ($changed) { $cfg.items = @($items); Save-Config }
    @($items)
}

function Find-SoundItem([string]$file) {
    if (-not $file -or [IO.Path]::GetFileName($file) -ne $file) { throw 'Unknown sound.' }
    $it = Get-SoundItems | Where-Object { $_.file -eq $file } | Select-Object -First 1
    if (-not $it) { throw "That sound isn't on the PC any more." }
    $it
}

function Get-SoundList {
    $dir = Get-SoundFolder
    [ordered]@{
        folder = $dir
        volume = [int](Get-SoundConfig).volume
        items  = @(Get-SoundItems | ForEach-Object {
            $len = try { (Get-Item -LiteralPath (Join-Path $dir $_.file)).Length } catch { 0 }
            [ordered]@{ file = $_.file; name = $_.name; volume = [int]$_.volume; color = [string]$_.color; kb = [int]($len / 1KB); hold = [bool]$_.hold; cat = [string]$_.cat }
        })
        categories = @((Get-SoundConfig).categories)
    }
}

function Update-Sounds {
    try { Repair-SoundDefaults } catch { }
    Stop-LostHolds
    foreach ($f in @($script:Playing.Keys)) {
        $a = $script:Playing[$f].alias
        $mode = try { [GlassDeckAudio]::Mci("status $a mode") } catch { 'gone' }
        if ($mode -notin 'playing', 'seeking', 'paused') { Stop-Sound $f }
    }
}

function Stop-Sound([string]$file) {
    $script:Holds.Remove($file)
    [GlassDeckMix]::Stop($file)
    $p = $script:Playing[$file]
    if (-not $p) { return }
    try { [GlassDeckAudio]::Mci("close $($p.alias)") | Out-Null } catch { }
    $script:Playing.Remove($file)
}

function Stop-AllSounds { [GlassDeckMix]::StopAll(); foreach ($f in @($script:Playing.Keys)) { Stop-Sound $f } }

# Tap a pad: play it; tap it again while it plays: stop it.
function Start-Sound([string]$file) {
    $it = Find-SoundItem $file
    if ($script:Playing.ContainsKey($file) -or (Test-MixPlaying $file)) { Stop-Sound $file; return '' }
    if ([GlassDeckMix]::Ready) { Start-MixSound $it; return '' }
    $script:AliasN++
    $alias = "gdsound$($script:AliasN)"
    $path = Join-Path (Get-SoundFolder) $it.file
    try {
        [GlassDeckAudio]::Mci("open `"$path`" type mpegvideo alias $alias") | Out-Null
        [GlassDeckAudio]::Mci("set $alias time format milliseconds") | Out-Null
        $vol = [int](10 * [double](Get-SoundConfig).volume * [double]$it.volume / 100)
        [GlassDeckAudio]::Mci("setaudio $alias volume to $vol") | Out-Null
        $len = 0; [void][int]::TryParse([GlassDeckAudio]::Mci("status $alias length"), [ref]$len)
        [GlassDeckAudio]::Mci("play $alias from 0") | Out-Null
    } catch {
        $why = if ($_.Exception.InnerException) { $_.Exception.InnerException.Message } else { $_.Exception.Message }
        try { [GlassDeckAudio]::Mci("close $alias") | Out-Null } catch { }
        throw "Couldn't play $($it.name): $why"
    }
    $script:Playing[$file] = @{ alias = $alias; len = $len }
    ''
}

function Get-SoundsPlaying {
    Update-Sounds
    Get-MixPlaying
    @($script:Playing.Keys | ForEach-Object {
        $p = $script:Playing[$_]
        $pos = 0; try { [void][int]::TryParse([GlassDeckAudio]::Mci("status $($p.alias) position"), [ref]$pos) } catch { }
        [ordered]@{ file = $_; pos = $pos; len = $p.len; paused = [bool]$p.paused }
    })
}

# What kind of audio file the bytes are, by their first bytes, not the name.
function Get-AudioType([byte[]]$b) {
    if (-not $b -or $b.Length -lt 12) { return $null }
    $a = [Text.Encoding]::ASCII
    if ($a.GetString($b, 0, 3) -eq 'ID3') { return '.mp3' }
    if ($b[0] -eq 0xFF -and ($b[1] -band 0xE0) -eq 0xE0) { return '.mp3' }
    if ($a.GetString($b, 0, 4) -eq 'RIFF' -and $a.GetString($b, 8, 4) -eq 'WAVE') { return '.wav' }
    if ($a.GetString($b, 4, 4) -eq 'ftyp') { return '.m4a' }
    if ($b[0] -eq 0x30 -and $b[1] -eq 0x26 -and $b[2] -eq 0xB2 -and $b[3] -eq 0x75) { return '.wma' }
    if ($a.GetString($b, 0, 4) -eq 'OggS') { throw "That's an OGG file, which Windows can't play. Pick the MP3 instead." }
    $null
}

function Save-SoundBytes([byte[]]$bytes, [string]$name) {
    if ($bytes.Length -gt $SoundMaxBytes) { throw 'Sounds can be up to 8 MB.' }
    $ext = Get-AudioType $bytes
    if (-not $ext) { throw "That isn't a sound file (MP3, WAV, M4A or WMA)." }
    $clean = (($name -replace '\.(mp3|wav|m4a|wma|ogg)$', '') -replace '[_]+', ' ' -replace "[^\p{L}\p{N} \-\(\)\.,!'&]", '').Trim(' .')
    if ($clean.Length -gt 60) { $clean = $clean.Substring(0, 60).Trim(' .') }
    if (-not $clean) { $clean = 'Sound' }
    $dir = Get-SoundFolder
    $file = "$clean$ext"; $n = 2
    while (Test-Path -LiteralPath (Join-Path $dir $file)) { $file = "$clean ($n)$ext"; $n++ }
    [IO.File]::WriteAllBytes((Join-Path $dir $file), $bytes)
    $null = Get-SoundItems
    $file
}

function Read-Capped($stream, [int]$max) {
    $ms = New-Object IO.MemoryStream
    $buf = New-Object byte[] 65536
    while (($r = $stream.Read($buf, 0, $buf.Length)) -gt 0) {
        $ms.Write($buf, 0, $r)
        if ($ms.Length -gt $max) { throw 'Sounds can be up to 8 MB.' }
    }
    , $ms.ToArray()
}

function Import-SoundUrl([string]$url, [string]$name) {
    $u = $null
    if (-not [uri]::TryCreate($url.Trim(), [UriKind]::Absolute, [ref]$u) -or $u.Scheme -notin @('http', 'https')) { throw 'Paste a link that starts with https://' }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $req = [Net.HttpWebRequest]::Create($u)
    $req.UserAgent = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) GlassDeck'
    $req.Timeout = 20000
    $resp = $req.GetResponse()
    try {
        if ($resp.ContentLength -gt $SoundMaxBytes) { throw 'Sounds can be up to 8 MB.' }
        $bytes = Read-Capped $resp.GetResponseStream() $SoundMaxBytes
        $final = $resp.ResponseUri
    } finally { $resp.Close() }
    if (-not $name) { $name = [uri]::UnescapeDataString([IO.Path]::GetFileNameWithoutExtension($final.AbsolutePath)) }
    $file = Save-SoundBytes $bytes $name
    "Added $([IO.Path]::GetFileNameWithoutExtension($file))"
}

# Query values decoded as UTF-8 (HttpListener would use the ANSI code page).
function Get-QueryValue($req, [string]$key) {
    foreach ($pair in ($req.Url.Query.TrimStart('?') -split '&')) {
        $kv = $pair -split '=', 2
        if ([uri]::UnescapeDataString($kv[0]) -eq $key -and $kv.Count -eq 2) { return [uri]::UnescapeDataString(($kv[1] -replace '\+', ' ')) }
    }
    $null
}

function Invoke-Sound($b) {
    switch ([string]$b.op) {
        'play' { return Start-Sound ([string]$b.file) }
        'stop' {
            if ($b.file) { Stop-Sound ([string]$b.file) } else { Stop-AllSounds }
            return ''
        }
        'update' {
            $it = Find-SoundItem ([string]$b.file)
            $nm = ([string]$b.name).Trim()
            if ($nm) { $it.name = $nm.Substring(0, [math]::Min(32, $nm.Length)) }
            if ($null -ne $b.volume) { $it.volume = [int][math]::Max(0, [math]::Min(100, [double]$b.volume)) }
            if ($null -ne $b.color) {
                if ([string]$b.color -notmatch '^(#[0-9A-Fa-f]{6})?$') { throw 'Bad colour.' }
                $it.color = [string]$b.color
            }
            Set-PadOptions $it $b
            Save-Config; return 'Saved'
        }
        'move' {
            $items = New-Object System.Collections.ArrayList (, @(Get-SoundItems))
            $it = Find-SoundItem ([string]$b.file)
            $to = [int][math]::Max(0, [math]::Min($items.Count - 1, [int]$b.index))
            $items.Remove($it); $items.Insert($to, $it)
            (Get-SoundConfig).items = @($items); Save-Config; return ''
        }
        'delete' {
            $it = Find-SoundItem ([string]$b.file)
            Stop-Sound $it.file
            [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile((Join-Path (Get-SoundFolder) $it.file), 'OnlyErrorDialogs', 'SendToRecycleBin')
            $null = Get-SoundItems
            return "Moved $($it.name) to the Recycle Bin"
        }
        'volume' {
            (Get-SoundConfig).volume = [int][math]::Max(0, [math]::Min(100, [double]$b.value)); Save-Config
            Update-Mix
            return ''
        }
        'folder' {
            Start-Process explorer.exe -ArgumentList "`"$(Get-SoundFolder)`""
            return 'The sounds folder is open on the PC'
        }
        'import' { return Import-SoundUrl ([string]$b.url) ([string]$b.name) }
    }
    Invoke-Pad $b
}

# pause, replay, hold-to-play and categories
. (Join-Path $PSScriptRoot 'GlassDeck.Pads.ps1')
# voice chat: mic + soundboard into a virtual microphone
. (Join-Path $PSScriptRoot 'GlassDeck.Mix.ps1')

# ------------------------------------------------------------------ mixer
function Get-Mixer {
    $out = [ordered]@{ ok = $true; output = $null; input = $null; apps = @() }
    try {
        foreach ($f in 0, 1) {
            $has = [GlassDeckAudio]::HasDevice($f)
            $out[$(if ($f) { 'input' } else { 'output' })] = [ordered]@{
                devices = @([GlassDeckAudio]::Devices($f) | ForEach-Object { [ordered]@{ id = $_.Id; name = $_.Name; default = $_.IsDefault } })
                volume  = if ($has) { [int][math]::Round(100 * [GlassDeckAudio]::GetVolume($f)) } else { $null }
                muted   = if ($has) { [GlassDeckAudio]::GetMute($f) } else { $null }
            }
        }
        $out.apps = @([GlassDeckAudio]::Apps() | Sort-Object { $_.Key -eq 'system' }, Name | ForEach-Object {
            [ordered]@{ key = $_.Key; name = $_.Name; volume = [int][math]::Round(100 * (Get-AppLevel $_.Key $_.Volume)); muted = $_.Muted; active = $_.Active }
        })
    } catch {
        $out.ok = $false; $out.error = $_.Exception.Message
    }
    $out
}

function Invoke-Mixer($b) {
    $flow = if ([int]$b.flow -eq 1) { 1 } else { 0 }
    $level = [float]([math]::Max(0, [math]::Min(100, [double]$b.value)) / 100)
    $on = $b.value -eq $true
    switch ([string]$b.op) {
        'volume' { [GlassDeckAudio]::SetVolume($flow, $level); return '' }
        'mute' { [GlassDeckAudio]::SetMute($flow, $on); return '' }
        'appvolume' { if (-not (Set-AppLevel ([string]$b.key) $level)) { throw "That app isn't playing sound any more." }; return '' }
        'appmute' { if (-not [GlassDeckAudio]::SetAppMute([string]$b.key, $on)) { throw "That app isn't playing sound any more." }; return '' }
        'device' {
            $d = @([GlassDeckAudio]::Devices($flow)) | Where-Object { $_.Id -eq [string]$b.id } | Select-Object -First 1
            if (-not $d) { throw "That device isn't connected." }
            [GlassDeckAudio]::SetDefault($d.Id)
            return "$(if ($flow) { 'Mic' } else { 'Sound' }): $($d.Name)"
        }
    }
    throw 'Unknown mixer action.'
}

# ------------------------------------------------------------ sys health
$script:Slow = @{}          # name -> @{ at; value } for things worth caching
$script:NetPrev = $null

function Get-Cached([string]$name, [int]$seconds, [scriptblock]$make) {
    $c = $script:Slow[$name]
    if ($c -and ((Get-Date) - $c.at).TotalSeconds -lt $seconds) { return $c.value }
    $v = $null
    try { $v = & $make } catch { }
    $script:Slow[$name] = @{ at = Get-Date; value = $v }
    $v
}

function Get-NetRates {
    $now = Get-Date
    $stats = @(Get-NetAdapter -Physical -ErrorAction SilentlyContinue | Where-Object Status -eq 'Up' |
        Get-NetAdapterStatistics -ErrorAction SilentlyContinue)
    $rx = [double]($stats | Measure-Object ReceivedBytes -Sum).Sum
    $tx = [double]($stats | Measure-Object SentBytes -Sum).Sum
    if (-not $rx) {
        # Some adapters give Get-NetAdapterStatistics nothing; .NET's own counters work everywhere
        $rx = 0; $tx = 0
        foreach ($n in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
            if ($n.OperationalStatus -ne 'Up' -or $n.NetworkInterfaceType -in 'Loopback', 'Tunnel') { continue }
            if ($n.Description -match 'Virtual|Hyper-V|VMware|VirtualBox|Loopback|TAP-|WAN Miniport|Bluetooth') { continue }
            try { $st = $n.GetIPStatistics(); $rx += $st.BytesReceived; $tx += $st.BytesSent } catch { }
        }
    }
    $down = $null; $up = $null
    if ($script:NetPrev) {
        $secs = ($now - $script:NetPrev.at).TotalSeconds
        if ($secs -gt 0.2) {
            $down = [math]::Max(0, ($rx - $script:NetPrev.rx) * 8 / $secs / 1e6)
            $up = [math]::Max(0, ($tx - $script:NetPrev.tx) * 8 / $secs / 1e6)
        }
    }
    $script:NetPrev = @{ at = $now; rx = $rx; tx = $tx }
    @{ downMbps = $down; upMbps = $up }
}

function Get-WifiInfo {
    $wifi = Get-NetAdapter -Physical -ErrorAction SilentlyContinue |
        Where-Object { $_.Status -eq 'Up' -and ($_.PhysicalMediaType -match '802\.11' -or $_.InterfaceDescription -match 'Wi-?Fi|Wireless|WLAN') } |
        Select-Object -First 1
    if (-not $wifi) {
        $eth = Get-NetAdapter -Physical -ErrorAction SilentlyContinue | Where-Object Status -eq 'Up' | Select-Object -First 1
        if ($eth) { return [ordered]@{ kind = 'Ethernet'; name = $eth.Name; link = $eth.LinkSpeed } }
        return $null
    }
    # netsh output is translated on non-English Windows, so read only the
    # language-proof bits: the SSID line and the one percentage (signal).
    $lines = @(netsh wlan show interfaces 2>$null)
    $ssid = ($lines | Where-Object { $_ -match '^\s*SSID\s*:' } | Select-Object -First 1) -replace '^\s*SSID\s*:\s*', ''
    $sig = $lines | ForEach-Object { if ($_ -match ':\s*(\d{1,3})\s*%\s*$') { [int]$Matches[1] } } | Select-Object -First 1
    [ordered]@{ kind = 'Wi-Fi'; name = $ssid; signal = $sig; link = $wifi.LinkSpeed }
}

function Get-Health {
    $s = Get-Sensors
    $cpuName = Get-Cached 'cpuName' 3600 { (Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim() }
    $gpuName = Get-Cached 'gpuName' 3600 {
        (Get-CimInstance Win32_VideoController | Where-Object { $_.Name -notmatch 'Basic|Remote|Virtual' } |
            Sort-Object AdapterRAM -Descending | Select-Object -First 1).Name
    }
    $os = Get-Cached 'os' 5 { Get-CimInstance Win32_OperatingSystem }
    $disks = Get-Cached 'disks' 60 {
        @(Get-PhysicalDisk | ForEach-Object { [ordered]@{ name = $_.FriendlyName; health = [string]$_.HealthStatus; type = [string]$_.MediaType } })
    }
    $volumes = Get-Cached 'volumes' 30 {
        @(Get-Volume | Where-Object { $_.DriveLetter -and $_.Size -gt 0 -and $_.DriveType -eq 'Fixed' } | Sort-Object DriveLetter | ForEach-Object {
            [ordered]@{ drive = "$($_.DriveLetter):"; label = $_.FileSystemLabel; sizeGB = [math]::Round($_.Size / 1GB); freeGB = [math]::Round($_.SizeRemaining / 1GB) }
        })
    }
    $ping = Get-Cached 'ping' 5 {
        $r = (New-Object Net.NetworkInformation.Ping).Send('1.1.1.1', 600)
        if ($r.Status -eq 'Success') { [int]$r.RoundtripTime } else { $null }
    }
    $wifi = Get-Cached 'wifi' 10 { Get-WifiInfo }

    $ramTotal = $null; $ramUsed = $null; $uptimeH = $null
    if ($os) {
        $ramTotal = [math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
        $ramUsed = [math]::Round(($os.TotalVisibleMemorySize - $os.FreePhysicalMemory) / 1MB, 1)
        $uptimeH = [math]::Round(((Get-Date) - $os.LastBootUpTime).TotalHours, 1)
    }

    $h = [ordered]@{
        sensorsOk = $s.ok
        cpu = [ordered]@{
            name  = $cpuName
            load  = $s.cpuLoad
            temp  = $s.cpuTemp
            clock = Pick '/(amd|intel)cpu/\d+/clock/' @('Core') -Average
            power = Pick '/(amd|intel)cpu/\d+/power/' @('Package')
        }
        gpu = [ordered]@{
            name    = $gpuName
            load    = $s.gpuLoad
            temp    = $s.gpuTemp
            hotspot = Pick '/gpu-[a-z]+/\d+/temperature/' @('Hot ?Spot')
            clock   = Pick '/gpu-[a-z]+/\d+/clock/' @('^GPU Core$', 'Core')
            power   = Pick '/gpu-[a-z]+/\d+/power/' @('Package', 'GPU Power', 'Core')
            memUsed = Pick '/gpu-[a-z]+/\d+/smalldata/' @('Memory Used')
            memTotal = Pick '/gpu-[a-z]+/\d+/smalldata/' @('Memory Total')
        }
        ram     = [ordered]@{ usedGB = $ramUsed; totalGB = $ramTotal }
        # @() because PowerShell unwraps a one-item list (one drive) into a lone object
        disks   = @($disks)
        volumes = @($volumes)
        net     = Get-NetRates
        wifi    = $wifi
        pingMs  = $ping
        uptimeH = $uptimeH
        fans    = $s.fans
        perf    = Get-Perf
        warnings = @()
    }

    $warn = New-Object System.Collections.ArrayList
    if ($s.cpuTemp -ge 88) { [void]$warn.Add("CPU is hot ($([int]$s.cpuTemp)°)") }
    if ($s.gpuTemp -ge 84) { [void]$warn.Add("GPU is hot ($([int]$s.gpuTemp)°)") }
    if ($ramTotal -and $ramUsed / $ramTotal -gt 0.9) { [void]$warn.Add('Memory is almost full') }
    foreach ($d in @($disks)) { if ($d -and $d.health -and $d.health -ne 'Healthy') { [void]$warn.Add("$($d.name): $($d.health)") } }
    foreach ($v in @($volumes)) { if ($v -and $v.sizeGB -gt 0 -and $v.freeGB / $v.sizeGB -lt 0.08) { [void]$warn.Add("$($v.drive) is nearly full ($($v.freeGB) GB left)") } }
    if ($wifi -and $wifi.signal -and $wifi.signal -lt 40) { [void]$warn.Add("Weak Wi-Fi ($($wifi.signal)%)") }
    $h.warnings = @($warn)
    $h
}

# ------------------------------------------------- task-manager numbers
# Performance counters through CIM: their class names are the same in every
# Windows language (Get-Counter paths are translated).
function Get-Perf {
    Get-Cached 'perf' 2 {
        $pi = Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -Filter "Name='_Total'" -ErrorAction SilentlyContinue
        $util = $null; $perfPct = $null
        if ($pi) { $util = [math]::Min(100, [double]$pi.PercentProcessorUtility); $perfPct = [double]$pi.PercentProcessorPerformance }
        if ($null -eq $util) {
            $p = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'"
            $util = [double]$p.PercentProcessorTime
        }
        $cpu = Get-Cached 'cpuStatic' 3600 { Get-CimInstance Win32_Processor | Select-Object -First 1 }
        $sys = Get-CimInstance Win32_PerfFormattedData_PerfOS_System
        $disks = @(Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk | Where-Object { $_.Name -ne '_Total' } | ForEach-Object {
            [ordered]@{
                name    = ($_.Name -replace '^\d+\s*', '')
                util    = [math]::Round([math]::Max(0, 100 - [double]$_.PercentIdleTime))
                readMBs = [math]::Round($_.DiskReadBytesPersec / 1MB, 1)
                writeMBs = [math]::Round($_.DiskWriteBytesPersec / 1MB, 1)
            }
        })
        [ordered]@{
            cpuUtil   = [math]::Round($util)
            speedGHz  = if ($perfPct -and $cpu.MaxClockSpeed) { [math]::Round($cpu.MaxClockSpeed * $perfPct / 100 / 1000, 2) } else { $null }
            baseGHz   = if ($cpu.MaxClockSpeed) { [math]::Round($cpu.MaxClockSpeed / 1000, 2) } else { $null }
            cores     = $cpu.NumberOfCores
            threads   = $cpu.NumberOfLogicalProcessors
            processes = $sys.Processes
            threadsRunning = $sys.Threads
            disks     = $disks
        }
    }
}

# Processes the tablet must never end.
$script:Protected = @('system', 'idle', 'registry', 'smss', 'csrss', 'wininit', 'winlogon', 'services', 'lsass', 'lsaiso',
    'svchost', 'fontdrvhost', 'dwm', 'memory compression', 'secure system', 'msmpeng', 'nissrv', 'securityhealthservice',
    'sihost', 'ctfmon', 'audiodg', 'spoolsv', 'wudfhost', 'conhost', 'dllhost', 'runtimebroker', 'searchindexer')

function Get-ProcessList {
    Get-Cached 'procs' 3 {
        $n = [Environment]::ProcessorCount
        $me = $PID
        $titled = @{}
        Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { $titled[$_.ProcessName.ToLower()] = $true }
        $rows = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
            Where-Object { $_.Name -ne '_Total' -and $_.Name -ne 'Idle' -and $_.IDProcess -ne $me }
        $groups = $rows | Group-Object { ($_.Name -replace '#\d+$', '') }
        @($groups | ForEach-Object {
            $name = $_.Name
            $cpu = ($_.Group | Measure-Object PercentProcessorTime -Sum).Sum / $n
            $mem = ($_.Group | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
            [ordered]@{
                name  = $name
                count = $_.Count
                cpu   = [math]::Round($cpu, 1)
                memMB = [math]::Round($mem)
                app   = [bool]$titled[$name.ToLower()]
                protected = $script:Protected -contains $name.ToLower()
            }
        } | Sort-Object { $_.cpu }, { $_.memMB } -Descending | Select-Object -First 60)
    }
}

function Stop-Named([string]$name) {
    if (-not $name) { throw 'No process given.' }
    if ($script:Protected -contains $name.ToLower()) { throw "$name is part of Windows and can't be ended from here." }
    $procs = @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Id -ne $PID })
    if (-not $procs.Count) { throw "$name isn't running." }
    $failed = 0
    foreach ($p in $procs) { try { $p.Kill() } catch { $failed++ } }
    $script:Slow.Remove('procs')
    if ($failed -eq $procs.Count) { throw "Windows wouldn't let GlassDeck end $name (it may be running as admin)." }
    "Ended $name"
}

# -------------------------------------------------------------- renaming
function Set-DeckName([string]$id, [string]$pageId, [string]$name) {
    $name = $name.Trim()
    if (-not $name) { throw "Name can't be empty." }
    if ($name.Length -gt 32) { $name = $name.Substring(0, 32) }
    if ($pageId) {
        $page = @($script:Config.pages) | Where-Object { $_.id -eq $pageId } | Select-Object -First 1
        if (-not $page) { throw "Unknown page." }
        $page.title = $name
    } else {
        $tile = Find-Tile $id
        if (-not $tile) { throw "Unknown button." }
        $tile | Add-Member -Force -NotePropertyName name -NotePropertyValue $name
    }
    Save-Config
}

# --------------------------------------------------------------- controls
$script:FanProfile = $null
$script:RgbColor = $null

function Invoke-External($exe, [string]$arguments, [string]$what, [switch]$Quiet) {
    if (-not $exe -or -not (Test-Path $exe)) { throw "$what isn't installed at $exe. Set the path in config.json." }
    if ($Quiet) {
        # OpenRGB attaches to its parent's console and logs there, which filled
        # GlassDeck's window. Run it under a hidden cmd of its own instead.
        Start-Process -FilePath "$env:SystemRoot\System32\cmd.exe" -ArgumentList "/d /c `"`"$exe`" $arguments >nul 2>&1`"" -WindowStyle Hidden
        return
    }
    Start-Process -FilePath $exe -ArgumentList $arguments -WindowStyle Hidden
}

function Invoke-Control([string]$type, [string]$value) {
    $c = $script:Config.controls
    switch ($type) {
        'media' {
            $vk = @{ playpause = 0xB3; next = 0xB0; prev = 0xB1; mute = 0xAD; voldown = 0xAE; volup = 0xAF }[$value]
            if (-not $vk) { throw "Unknown media key." }
            [GlassDeckNative]::Key([byte]$vk); return ''
        }
        'fan' {
            $p = @($c.fanProfiles) | Where-Object { $_.id -eq $value } | Select-Object -First 1
            if (-not $p) { throw "Unknown fan profile." }
            if ($p.exe) {
                # a profile can still hand over to FanControl, if config.json says so
                Invoke-External $p.exe $p.args 'FanControl'
                $script:FanProfile = $p.id; return "Fans: $($p.name)"
            }
            if ($p.id -ne 'auto' -and -not (Get-Curve $p.id)) { throw "Unknown fan profile." }
            (Get-CoolingConfig).fanMode = $p.id; Save-Config
            $script:FanProfile = $null
            if (-not (Get-Sensors).ok) { throw 'Fan control needs LibreHardwareMonitor running. Run install.cmd on the PC.' }
            Update-Cooling -Force
            return "Fans: $(if ($p.id -eq 'auto') { $script:AutoName } else { $p.name })"
        }
        'fancurve' {
            # value: {"id":"quiet","name":"Silent","source":"cpu","points":[[30,25],...]}
            $v = try { $value | ConvertFrom-Json } catch { $null }
            if (-not $v) { throw 'Bad fan curve.' }
            $p = Get-FanProfile ([string]$v.id)
            if (-not $p -or $p.id -eq 'auto' -or $p.exe) { throw "That fan mode can't be edited." }
            if ([string]$v.reset -eq 'true' -or $v.reset -eq $true) {
                foreach ($k in 'points', 'source') { if ($p.PSObject.Properties[$k]) { $p.PSObject.Properties.Remove($k) } }
            } else {
                $pts = @($v.points)
                if ($pts.Count -lt 2 -or $pts.Count -gt 8) { throw 'A curve needs 2 to 8 points.' }
                $clean = @(); $lastT = -1
                foreach ($pt in $pts) {
                    $tt = [double]$pt[0]; $pc = [double]$pt[1]
                    if ($tt -le $lastT -or $tt -lt 0 -or $tt -gt 110 -or $pc -lt 0 -or $pc -gt 100) { throw 'Curve points must go left to right, 0-110 °C, 0-100 %.' }
                    $clean += , @([math]::Round($tt), [math]::Round($pc)); $lastT = $tt
                }
                $src = if ([string]$v.source -in @('cpu', 'gpu', 'max')) { [string]$v.source } else { 'max' }
                $p | Add-Member -Force -NotePropertyName points -NotePropertyValue $clean
                $p | Add-Member -Force -NotePropertyName source -NotePropertyValue $src
                $name = ([string]$v.name).Trim()
                if ($name) { $p.name = $name.Substring(0, [math]::Min(20, $name.Length)) }
            }
            Save-Config
            if ((Get-CoolingConfig).fanMode -eq $p.id) { Update-Cooling -Force }
            return "Saved $($p.name)"
        }
        'pump' {
            if ($value -notin @('auto', 'quiet', 'standard', 'max')) { throw "Unknown pump mode." }
            $s = Get-Sensors
            if (-not $s.ok) { throw 'Pump control needs LibreHardwareMonitor running. Run install.cmd on the PC.' }
            if ($value -ne 'auto' -and -not @(Get-PumpIds @($s.controls | Where-Object { $_ })).Count) { throw 'Hold the AIO tile and pick which fan header the pump is on.' }
            (Get-CoolingConfig).pumpMode = $value; Save-Config
            Update-Cooling -Force
            return "Pump: $(if ($value -eq 'auto') { $script:AutoName } else { (Get-Culture).TextInfo.ToTitleCase($value) })"
        }
        'pumpheader' {
            $s = Get-Sensors
            if ($value -and -not (@($s.controls | Where-Object { $_ }) | Where-Object { $_.id -eq $value })) { throw "That fan header isn't there." }
            $cool = Get-CoolingConfig
            # whatever was the pump goes back to the BIOS before roles change
            Reset-Cooling
            $cool.pumpIds = @(@($value) | Where-Object { $_ })
            $script:PumpGuess = $null
            Save-Config
            Update-Cooling -Force
            return $(if ($value) { 'Pump header saved' } else { 'Pump header: automatic' })
        }
        'rgb' {
            if ($value -notmatch '^[0-9A-Fa-f]{6}$') { throw "Bad colour." }
            if (-not (Set-AllLights $value)) { Invoke-External $c.rgb.exe ($c.rgb.args -replace '\{hex\}', $value.ToUpper()) 'OpenRGB' -Quiet }
            $script:RgbColor = $value.ToUpper(); return ''
        }
        'power' {
            switch ($value) {
                'lock'     { Start-Process rundll32.exe 'user32.dll,LockWorkStation'; return 'Locked' }
                'sleep'    { [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false) | Out-Null; return 'Sleeping' }
                'restart'  { Start-Process shutdown.exe '/r /t 10'; return 'Restarting in 10 s' }
                'shutdown' { Start-Process shutdown.exe '/s /t 10'; return 'Shutting down in 10 s' }
                'cancel'   { Start-Process shutdown.exe '/a'; return 'Cancelled' }
                default    { throw "Unknown power action." }
            }
        }
        default { throw "Unknown control." }
    }
}

# --------------------------------------------------------- custom tiles
function Set-Tile([string]$pageId, [int]$index, $body) {
    $page = @($script:Config.pages) | Where-Object { $_.id -eq $pageId -and $_.kind -eq 'apps' } | Select-Object -First 1
    if (-not $page) { throw "That page can't be edited." }
    if ($index -lt 0 -or $index -ge 12) { throw "Bad slot." }
    $tiles = @($page.tiles)
    while ($tiles.Count -lt 12) { $tiles += $null }

    if ($null -eq $body -or -not $body.appId) {
        $tiles[$index] = $null
    } else {
        # Only apps that are really installed can be added: the tablet can't
        # make the PC run an arbitrary command.
        $app = Get-InstalledApps | Where-Object { $_.id -eq $body.appId } | Select-Object -First 1
        if (-not $app) { throw "That app isn't installed." }
        $name = [string]$body.name
        if (-not $name) { $name = $app.name }
        if ($name.Length -gt 32) { $name = $name.Substring(0, 32) }
        $tiles[$index] = [pscustomobject]@{
            id = 'c' + [guid]::NewGuid().ToString('N').Substring(0, 8)
            name = $name; icon = 'pc'; color = '#3A3A3C'
            app = $app.name; appId = $app.id; open = ''; process = @()
        }
    }
    $page.tiles = $tiles
    Save-Config
}

# --------------------------------------------------------------- icons
$script:IconCache = @{}

function Get-TileIcon($tile) {
    if ($script:IconCache.ContainsKey($tile.id)) { return $script:IconCache[$tile.id] }
    $png = $null
    $appId = Resolve-AppId $tile
    try {
        if ($appId) { $png = [GlassDeckNative]::ShellIconPng("shell:AppsFolder\$appId", 256) }
    } catch { }
    if (-not $png -and $tile.open -and $tile.open -match '\.exe$') {
        try {
            $exe = (Get-Command $tile.open -ErrorAction Stop).Source
            $png = [GlassDeckNative]::ExeIconPng($exe)
        } catch { }
    }
    $script:IconCache[$tile.id] = $png
    $png
}

# ------------------------------------------------------------------ HTTP
function Get-Mac {
    try {
        $idx = (Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object RouteMetric | Select-Object -First 1).ifIndex
        (Get-NetAdapter -InterfaceIndex $idx).MacAddress -replace '-', ':'
    } catch { '' }
}

function Send-Bytes($ctx, [int]$status, [byte[]]$bytes, [string]$type) {
    $r = $ctx.Response
    $r.StatusCode = $status
    $r.ContentType = $type
    $r.Headers['Access-Control-Allow-Origin'] = '*'
    $r.Headers['Cache-Control'] = if ($type -like 'image/*') { 'max-age=86400' } else { 'no-store' }
    $r.ContentLength64 = $bytes.Length
    $r.OutputStream.Write($bytes, 0, $bytes.Length)
    $r.OutputStream.Close()
}

function Send-Json($ctx, [int]$status, $obj) {
    $json = ConvertTo-Json -InputObject $obj -Depth 20 -Compress
    Send-Bytes $ctx $status ([Text.Encoding]::UTF8.GetBytes($json)) 'application/json; charset=utf-8'
}

function Read-Body($ctx) {
    $reader = New-Object IO.StreamReader($ctx.Request.InputStream, [Text.Encoding]::UTF8)
    $text = $reader.ReadToEnd()
    if ($text) { $text | ConvertFrom-Json } else { $null }
}

$script:Failures = @{}

function Test-Pin($ctx) {
    $ip = $ctx.Request.RemoteEndPoint.Address.ToString()
    $f = $script:Failures[$ip]
    if ($f -and $f.count -ge 8 -and ((Get-Date) - $f.at).TotalSeconds -lt 60) { return $false }
    $pin = $ctx.Request.Headers['X-Deck-Pin']
    if (-not $pin) { $pin = $ctx.Request.QueryString['pin'] }
    if ($pin -eq $script:Config.pin) { $script:Failures.Remove($ip); return $true }
    if (-not $f) { $f = @{ count = 0; at = Get-Date } }
    $f.count++; $f.at = Get-Date
    $script:Failures[$ip] = $f
    $false
}

function Get-Layout {
    $c = $script:Config.controls
    [ordered]@{
        host     = $env:COMPUTERNAME
        pages    = $script:Config.pages
        monitors = @(Get-MonitorsPublic)
        closable = @(foreach ($p in $script:Config.pages) { foreach ($t in $p.tiles) { if ($t -and -not $t.widget -and (Get-ProcessNames $t).Count) { $t.id } } })
        controls = [ordered]@{
            fanProfiles = @(@($c.fanProfiles) | ForEach-Object {
                $o = [ordered]@{ id = $_.id; name = $(if ($_.id -eq 'auto') { $script:AutoName } else { $_.name }) }
                if ($_.id -ne 'auto' -and -not $_.exe) { $o.points = @(Get-Curve $_.id); $o.source = Get-CurveSource $_.id; $o.edited = [bool]$_.PSObject.Properties['points'] }
                $o
            })
            pumpModes   = @(
                [ordered]@{ id = 'auto'; name = $script:AutoName }, [ordered]@{ id = 'quiet'; name = 'Quiet' },
                [ordered]@{ id = 'standard'; name = 'Standard' }, [ordered]@{ id = 'max'; name = 'Max' })
            rgbPresets  = @($c.rgbPresets)
        }
    }
}

function Get-State {
    $running = New-Object System.Collections.ArrayList
    $procNames = @{}
    Get-Process | ForEach-Object { $procNames[$_.ProcessName.ToLower()] = $true }
    foreach ($page in $script:Config.pages) {
        foreach ($t in $page.tiles) {
            if (-not $t -or $t.widget) { continue }
            foreach ($n in (Get-ProcessNames $t)) {
                if ($procNames[$n.ToLower()]) { [void]$running.Add($t.id); break }
            }
        }
    }
    $sens = Get-Sensors
    if ($null -eq $sens.cpuLoad) {
        $perf = Get-Perf
        if ($perf) { $sens.cpuLoad = $perf.cpuUtil }
    }
    $cooling = Get-CoolingState
    $playing = try { @(Get-SoundsPlaying) } catch { @() }
    [ordered]@{
        playing    = $playing
        running    = @($running)
        sensors    = $sens
        fanProfile = if ($script:FanProfile) { $script:FanProfile } else { $cooling.fanMode }
        cooling    = $cooling
        rgb        = $script:RgbColor
        lights     = Get-LightsState
    }
}

. (Join-Path $PSScriptRoot 'GlassDeck.Display.ps1')

function Invoke-Request($ctx) {
    $req = $ctx.Request
    $path = $req.Url.AbsolutePath.TrimEnd('/')
    $method = $req.HttpMethod

    if ($method -eq 'OPTIONS') {
        $r = $ctx.Response
        $r.Headers['Access-Control-Allow-Origin'] = '*'
        $r.Headers['Access-Control-Allow-Methods'] = 'GET, POST, PUT, OPTIONS'
        $r.Headers['Access-Control-Allow-Headers'] = 'Content-Type, X-Deck-Pin'
        $r.Headers['Access-Control-Allow-Private-Network'] = 'true'
        $r.Headers['Access-Control-Max-Age'] = '600'
        $r.StatusCode = 204
        $r.Close()
        return
    }

    if ($path -eq '/hello') {
        $hello = [ordered]@{ app = 'GlassDeck'; version = $Version; host = $env:COMPUTERNAME; mac = (Get-Mac); id = $script:Config.pcId }
        $nonce = $req.QueryString['nonce']
        if ($nonce -and $nonce.Length -le 64) { $hello.proof = Get-Proof $nonce }
        Send-Json $ctx 200 $hello
        return
    }

    if (-not (Test-Pin $ctx)) { Send-Json $ctx 401 @{ error = 'Wrong PIN.' }; return }

    switch -Regex ("$method $path") {
        '^GET /layout$'  { Send-Json $ctx 200 (Get-Layout); return }
        '^GET /pair$'    { Send-Json $ctx 200 ([ordered]@{ id = $script:Config.pcId; key = $script:Config.pairKey }); return }
        '^GET /state$'   { Send-Json $ctx 200 (Get-State); return }
        '^GET /apps$'    { Send-Json $ctx 200 @(Get-InstalledApps); return }
        '^GET /monitors$' { Send-Json $ctx 200 @(Get-MonitorsPublic); return }
        '^GET /icon$' {
            $id = $req.QueryString['id']
            $tile = if ($id) { Find-Tile $id } else { $null }
            if (-not $tile -and $req.QueryString['proc']) {
                $pn = $req.QueryString['proc']
                $key = 'proc:' + $pn
                $png = $script:IconCache[$key]
                if (-not $script:IconCache.ContainsKey($key)) {
                    $exe = (Get-Process -Name $pn -ErrorAction SilentlyContinue | Where-Object Path | Select-Object -First 1).Path
                    if ($exe) { try { $png = [GlassDeckNative]::ShellIconPng($exe, 256) } catch { try { $png = [GlassDeckNative]::ExeIconPng($exe) } catch { } } }
                    $script:IconCache[$key] = $png
                }
                if ($png) { Send-Bytes $ctx 200 $png 'image/png' } else { Send-Json $ctx 404 @{ error = 'No icon.' } }
                return
            }
            if (-not $tile -and $req.QueryString['app']) { $tile = [pscustomobject]@{ id = 'app:' + $req.QueryString['app']; appId = $req.QueryString['app'] } }
            $png = if ($tile) { Get-TileIcon $tile } else { $null }
            if ($png) { Send-Bytes $ctx 200 $png 'image/png' } else { Send-Json $ctx 404 @{ error = 'No icon.' } }
            return
        }
        '^POST /action$' {
            $b = Read-Body $ctx
            $msg = Invoke-TileAction ([string]$b.id) ([string]$b.action) ([int]$b.monitor)
            Send-Json $ctx 200 @{ ok = $true; message = $msg }; return
        }
        '^POST /control$' {
            $b = Read-Body $ctx
            $msg = Invoke-Control ([string]$b.type) ([string]$b.value)
            Send-Json $ctx 200 @{ ok = $true; message = $msg }; return
        }
        '^GET /health$'  { Send-Json $ctx 200 (Get-Health); return }
        '^GET /windows$' { Send-Json $ctx 200 (Get-Windows); return }
        '^POST /window$' {
            $b = Read-Body $ctx
            $msg = Set-WindowZone ([string]$b.id) ([string]$b.op) ([int]$b.monitor) ([string]$b.zone) ([double]$b.fx) ([double]$b.fy)
            Send-Json $ctx 200 @{ ok = $true; message = $msg }; return
        }
        '^POST /windows/closeall$' {
            $b = Read-Body $ctx
            $n = Close-AllWindows @($b.only | Where-Object { $_ } | ForEach-Object { [string]$_ })
            Send-Json $ctx 200 @{ ok = $true; closed = $n; message = $(if ($n) { "Closing $n app$(if ($n -ne 1) { 's' })" } else { 'Nothing to close' }) }; return
        }
        '^GET /processes$' { Send-Json $ctx 200 @(Get-ProcessList); return }
        '^POST /endtask$' {
            $b = Read-Body $ctx
            Send-Json $ctx 200 @{ ok = $true; message = (Stop-Named ([string]$b.name)) }; return
        }
        '^POST /rename$' {
            $b = Read-Body $ctx
            Set-DeckName ([string]$b.id) ([string]$b.page) ([string]$b.name)
            Send-Json $ctx 200 (Get-Layout); return
        }
        '^GET /sounds$' { Send-Json $ctx 200 (Get-SoundList); return }
        '^POST /sound$' {
            $b = Read-Body $ctx
            $msg = Invoke-Sound $b
            Send-Json $ctx 200 @{ ok = $true; message = $msg; sounds = (Get-SoundList) }; return
        }
        '^POST /sound/upload$' {
            # raw bytes, name in the query: big files never go through JSON
            if ($req.ContentLength64 -gt $SoundMaxBytes) { throw 'Sounds can be up to 8 MB.' }
            $bytes = Read-Capped $req.InputStream $SoundMaxBytes
            $file = Save-SoundBytes $bytes ([string](Get-QueryValue $req 'name'))
            Send-Json $ctx 200 @{ ok = $true; message = "Added $([IO.Path]::GetFileNameWithoutExtension($file))"; file = $file; sounds = (Get-SoundList) }; return
        }
        '^GET /lights/report$' { Send-Json $ctx 200 (Get-LightsReport); return }
        '^GET /lights$' { Send-Json $ctx 200 (Get-Lights ($req.QueryString['fresh'] -eq '1')); return }
        '^POST /lights$' {
            $b = Read-Body $ctx
            $msg = Invoke-Lights $b
            Send-Json $ctx 200 @{ ok = $true; message = $msg; lights = (Get-Lights) }; return
        }
        '^GET /mixer$' { Send-Json $ctx 200 (Get-Mixer); return }
        '^POST /mixer$' {
            $b = Read-Body $ctx
            $msg = Invoke-Mixer $b
            Send-Json $ctx 200 @{ ok = $true; message = $msg; mixer = (Get-Mixer) }; return
        }
        '^GET /mix$' { Send-Json $ctx 200 (Get-Mix); return }
        '^POST /mix$' {
            $b = Read-Body $ctx
            $msg = Invoke-Mix $b
            Send-Json $ctx 200 @{ ok = $true; message = $msg; mix = (Get-Mix) }; return
        }
        '^GET /display$'  { Send-Json $ctx 200 (Get-Display); return }
        '^POST /display$' { Send-Json $ctx 200 (Invoke-Display (Read-Body $ctx)); return }
        '^PUT /tile$' {
            $b = Read-Body $ctx
            Set-Tile ([string]$b.page) ([int]$b.index) $b.tile
            Send-Json $ctx 200 (Get-Layout); return
        }
    }
    Send-Json $ctx 404 @{ error = 'Not found.' }
}

# ------------------------------------------------------------------- main
Read-Config

if ($SelfTest) {
    # Used by CI: everything but the listener.
    $null = Get-Layout | ConvertTo-Json -Depth 20
    $null = Get-State | ConvertTo-Json -Depth 20
    $mix = Get-Mixer
    Write-Output "mixer: ok=$($mix.ok) $($mix.error) outputs=$(@($mix.output.devices).Count) apps=$(@($mix.apps).Count)"
    Write-Output "sounds folder: $((Get-SoundList).folder)"
    Write-Output "SELFTEST OK: $(@(Get-InstalledApps).Count) apps, $(@(Get-Monitors).Count) display(s)"
    return
}

try { Start-Mix } catch { Write-Warning "Voice chat sound: $($_.Exception.Message)" }

$port = [int]$script:Config.port
$listener = New-Object System.Net.HttpListener
$listener.Prefixes.Add("http://+:$port/")
try {
    $listener.Start()
} catch {
    Write-Warning "Couldn't open port $port to the network. Run install.ps1 as administrator once."
    $listener = New-Object System.Net.HttpListener
    $listener.Prefixes.Add("http://localhost:$port/")
    $listener.Start()
}

$ips = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue |
    Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | ForEach-Object { $_.IPAddress })
Write-Host ''
Write-Host "  GlassDeck $Version is running on $env:COMPUTERNAME" -ForegroundColor Cyan
Write-Host "  Address: $($ips -join ', ')  port $port"
Write-Host "  PIN:     $($script:Config.pin)" -ForegroundColor Yellow
Write-Host ''

try { Start-HeatGuard } catch { Write-Warning "The heat guard didn't start: $($_.Exception.Message)" }
try {
    while ($listener.IsListening) {
        $task = $listener.GetContextAsync()
        # fan curves keep running between requests, tablet or not
        while (-not $task.AsyncWaitHandle.WaitOne(500)) { try { Update-Cooling } catch { }; try { Update-Sounds } catch { }; try { Update-Lights } catch { } }
        $ctx = $task.GetAwaiter().GetResult()
        try {
            Invoke-Request $ctx
        } catch {
            try { Send-Json $ctx 400 @{ error = $_.Exception.Message } } catch { }
        }
        try { Update-Cooling } catch { }
        try { Update-Lights } catch { }
    }
} finally {
    # hand every header back to the BIOS when GlassDeck stops
    Stop-HeatGuard
    Reset-Cooling
    Stop-AllSounds
    Stop-Mix
    Stop-Display
}
