# Checks pc/GlassDeck.Rgb.cs and the report against dev/fake-openrgb.mjs.
#   powershell -File dev/lights.test.ps1      (CI, Windows PowerShell 5.1)
#   pwsh -File dev/lights.test.ps1            (any OS)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
# newer PowerShells would accept C# that 5.1 can't compile
$lang = if ($PSVersionTable.PSVersion.Major -ge 7) { @{ CompilerOptions = '-langversion:5' } } else { @{} }
Add-Type -Path (Join-Path $root 'pc/GlassDeck.Rgb.cs') -IgnoreWarnings @lang
if (-not $env:ProgramFiles) { $env:ProgramFiles = [IO.Path]::GetTempPath() }
. (Join-Path $root 'pc/GlassDeck.Rgb.ps1')

$port = 16742
$log = Join-Path ([IO.Path]::GetTempPath()) "fake-openrgb-$PID.log"
$node = (Get-Command node -CommandType Application | Select-Object -First 1).Source

function Assert($ok, [string]$what) { if (-not $ok) { throw "FAILED: $what" } }
function Codes($r) { @($r.findings | ForEach-Object { $_.code }) }

function Invoke-Fake([string]$scenario, [int]$protocol, [scriptblock]$check) {
    Remove-Item $log -ErrorAction SilentlyContinue
    $psi = New-Object Diagnostics.ProcessStartInfo $node, "`"$(Join-Path $PSScriptRoot 'fake-openrgb.mjs')`" $scenario --port $port --protocol $protocol --log `"$log`""
    $psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true
    $p = [Diagnostics.Process]::Start($psi)
    try {
        Assert ($p.StandardOutput.ReadLine() -like 'fake OpenRGB*') "the fake server starts ($scenario)"
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $scan = [GlassDeckRgb]::Scan($port)
        $ms = $sw.ElapsedMilliseconds
        $r = ConvertTo-LightsReport $scan
        & $check $r $scan $ms
        # 0 and 1 read devices, 40, 50 and 52 introduce the client, 121 reads the USB list
        $ids = @(if (Test-Path $log) { Get-Content $log })
        $bad = @($ids | Where-Object { $_ -notin '0', '1', '40', '50', '52', '121' })
        Assert (-not $bad.Count) "only reading requests are sent ($scenario sent $($bad -join ', '))"
        # the report may be passed around: no serial numbers or device paths
        $all = (ConvertTo-Json $r -Depth 12) + ((Format-LightsReport $r) -join "`n")
        Assert ($all -notmatch 'SECRET') "no serial numbers or paths in the report ($scenario)"
        Write-Host "ok  $scenario, protocol $protocol ($ms ms): $((Codes $r) -join ', ')"
    } finally { if (-not $p.HasExited) { $p.Kill() }; $p.WaitForExit(); Remove-Item $log -ErrorAction SilentlyContinue }
}

Invoke-Fake 'zero' 6 {
    param($r, $scan)
    Assert ($r.openrgb.ok -and $r.openrgb.protocol -eq 6 -and $r.openrgb.name -eq 'OpenRGB 1.1 (fake)') "handshake: $($r.openrgb | ConvertTo-Json -Compress)"
    Assert (@($r.devices).Count -eq 2) 'two devices'
    $k = $r.devices[0]; $b = $r.devices[1]
    Assert ($k.type -eq 'keyboard' -and $k.leds -eq 104 -and $k.label -eq "Tastatur $([char]0xFC)" -and $k.mode -eq 'Direct') 'keyboard read, with its matrix and label'
    Assert ($b.type -eq 'motherboard' -and $b.name -eq 'B550M GAMING X WIFI6' -and $b.mode -eq 'Static' -and $b.id -eq 7) 'board read'
    Assert ((@($b.zones | ForEach-Object { $_.name }) -join ',') -eq 'D_LED1,D_LED2,LED_C1,LED_CPU,LED_C2') 'all five zones'
    $h = $b.zones[0]
    Assert ($h.resizable -and $h.leds -eq 0 -and $h.max -eq 1024 -and $null -eq $h.mode) 'D_LED1 is a resizable header at 0'
    Assert (-not $b.zones[2].resizable) 'LED_C1 has a fixed size'
    Assert ($h.modes -contains 'Breathing' -and $h.modes -notcontains 'Wave 1') "a header's own modes"
    $m = $scan.Devices[1].Modes[2]
    Assert ($m.Name -eq 'Breathing' -and $m.SpeedMax -eq 9 -and $m.Speed -eq 4 -and $m.BrightnessMax -eq 255 -and $m.Brightness -eq 255 -and $m.Colors.Length -eq 1 -and $m.Colors[0] -eq 255) 'mode details'
    Assert (@(Codes $r)[0] -eq 'headers-zero') "0-LED headers reported first: $(Codes $r)"
    Assert (@($r.chips).Count -eq 2 -and @($r.chips | Where-Object { $_.lighting }).Count -eq 1) 'the chip and its lighting interface'
}
Invoke-Fake 'sized' 6 {
    param($r)
    $c = Codes $r
    Assert ($c -contains 'header-zero' -and $c -contains 'headers-set' -and $c -notcontains 'headers-zero') "one header set, one empty: $c"
    Assert ($r.devices[1].zones[0].leds -eq 60) '60 LEDs on D_LED1'
}
Invoke-Fake 'noboard' 6 { param($r) Assert ((Codes $r) -contains 'board-chip-unused') "chip there, board not taken: $(Codes $r)" }
Invoke-Fake 'nochip' 6 { param($r) Assert ((Codes $r) -contains 'board-chip-missing') "no chip: $(Codes $r)" }
Invoke-Fake 'lossy' 6 { param($r) Assert (@($r.devices).Count -eq 2) 'a request OpenRGB slept through is sent again' }
foreach ($v in 5, 4, 3, 1) {
    Invoke-Fake 'sized' $v {
        param($r)
        Assert ($r.openrgb.ok -and $r.openrgb.protocol -eq $v -and @($r.devices).Count -eq 2) "protocol $v is read"
        Assert ($r.devices[1].zones[0].resizable -and $r.devices[1].zones[0].leds -eq 60 -and -not $r.devices[1].zones[2].resizable) "header sizes at protocol $v"
        Assert (-not $r.chipsRead) "no USB list at protocol $v"
    }.GetNewClosure()
}
Invoke-Fake 'noboard' 5 { param($r) Assert ((Codes $r) -contains 'board-missing') "doesn't guess about the chip: $(Codes $r)" }
Invoke-Fake 'silent' 6 { param($r, $scan, $ms) Assert ([string]$scan.Fault -eq 'Timeout' -and $ms -lt 8000) "a silent server is given up on ($($scan.Fault), $ms ms)" }
Invoke-Fake 'garbage' 6 { param($r, $scan) Assert ([string]$scan.Fault -eq 'NotOpenRgb' -and (Codes $r) -contains 'openrgb-fault') "something else on the port: $($scan.Fault)" }

$scan = [GlassDeckRgb]::Scan($port)
Assert ([string]$scan.Fault -eq 'Refused') "nothing listening: $($scan.Fault)"
$scan.OpenRgbRunning = $false
Assert ((@(Get-LightsFindings $scan $false $false))[0].code -eq 'openrgb-missing') 'not installed'
Assert ((@(Get-LightsFindings $scan $true $false))[0].code -eq 'openrgb-stopped') 'installed, not running'
$scan.OpenRgbRunning = $true
Assert ((@(Get-LightsFindings $scan $true $false))[0].code -eq 'openrgb-no-server') 'running without its server'
Write-Host 'ok  nothing listening'

# a cut-off packet is an error, never a wrong reading
$threw = $false
try { [void][OpenRgbClient]::ParseDevice(0, [byte[]](1..40), 6) } catch { $threw = $true }
Assert $threw 'a cut-off device block is refused'

# ------------------------------------------------------- setting headers up
# Stand-ins for what GlassDeck.ps1 gives GlassDeck.Rgb.ps1
$script:Saves = 0
function Save-Config { $script:Saves++; $script:Config = ConvertTo-Json $script:Config -Depth 10 | ConvertFrom-Json }
function New-TestConfig { $script:Saves = 0; $script:Config = '{"controls":{"rgb":{"exe":""}}}' | ConvertFrom-Json; $script:LightsSeen = $null; $script:LightsRepairs = 0; $script:RgbColor = $null }
function Wait-Lights {
    for ($i = 0; $i -lt 100; $i++) { $l = Get-Lights; if (-not $l.busy) { return $l }; Start-Sleep -Milliseconds 100 }
    throw 'FAILED: the lights worker never finished'
}
function Start-Fake([string]$scenario, [int]$protocol) {
    Remove-Item $log -ErrorAction SilentlyContinue
    $psi = New-Object Diagnostics.ProcessStartInfo $node, "`"$(Join-Path $PSScriptRoot 'fake-openrgb.mjs')`" $scenario --port $port --protocol $protocol --log `"$log`""
    $psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true
    $p = [Diagnostics.Process]::Start($psi)
    Assert ($p.StandardOutput.ReadLine() -like 'fake OpenRGB*') "the fake server starts ($scenario)"
    $p
}
function Stop-Fake($p) { if (-not $p.HasExited) { $p.Kill() }; $p.WaitForExit() }
function Changes { @(Get-Content $log | Where-Object { $_ -match '^1\d\d\d' }) }
function Header([string]$zone) { @(Get-LightHeaders) | Where-Object { $_.zone -eq $zone } }
function Send([hashtable]$b) { Invoke-Lights ([pscustomobject]$b) }
function Refused([hashtable]$b) { try { [void](Send $b); $false } catch { $true } }
$script:RgbPort = $port
$board = 'B550M GAMING X WIFI6'

foreach ($v in 6, 5) {
    New-TestConfig
    $p = Start-Fake 'zero' $v
    try {
        [GlassDeckRgb]::ScanNow($port)
        $st = Get-LightsState
        Assert ($st.headers -eq 2 -and $st.dark -eq 2 -and $script:Saves -eq 0) 'two dark headers, and looking saves nothing'
        Assert (-not $script:Config.controls.PSObject.Properties['lights']) 'looking leaves config.json alone'
        Assert (Refused @{ op = 'set'; device = $board; zone = 'D_LED1'; leds = 0 }) 'a size of 0 is refused'
        Assert (Refused @{ op = 'set'; device = $board; zone = 'D_LED1'; leds = 5000 }) 'a size past the maximum is refused'
        Assert (Refused @{ op = 'set'; device = $board; zone = 'LED_C1'; leds = 5 }) 'a fixed light is refused'
        Assert (-not (Changes).Count) 'nothing refused reached OpenRGB'

        $sw = [Diagnostics.Stopwatch]::StartNew()
        [void](Send @{ op = 'set'; device = $board; zone = 'D_LED1'; leds = 60; name = 'Case fans' })
        Assert ($sw.ElapsedMilliseconds -lt 500) 'setting a size returns at once'
        $l = Wait-Lights
        Assert (-not $l.error) "no error: $($l.error)"
        $h = Header 'D_LED1'
        Assert ($h.leds -eq 60 -and $h.name -eq 'Case fans' -and $h.checked) 'the size and name stick'
        Assert ((Changes) -join '|' -eq '1000 D_LED1 leds=60|1101 mode=Static') "resized, then shown the board's own effect: $((Changes) -join '|')"
        Assert ((Get-LightsState).dark -eq 1) 'one header still dark'

        [void](Send @{ op = 'empty'; device = $board; zone = 'D_LED2' }); [void](Wait-Lights)
        Assert ((Get-LightsState).dark -eq 0) 'an empty header is no longer reported'
        Assert (Refused @{ op = 'empty'; device = $board; zone = 'D_LED1' }) "a header with LEDs can't be called empty"

        # counting by eye, then changing your mind
        Clear-Content $log
        [void](Send @{ op = 'find'; device = $board; zone = 'D_LED1'; at = 24 }); [void](Wait-Lights)
        [void](Send @{ op = 'find'; device = $board; zone = 'D_LED1'; at = 25 }); $l = Wait-Lights
        Assert (-not $l.error) "no error while counting: $($l.error)"
        Assert ((Changes) -contains '1051 D_LED1 n=256 red=24 blue=23' -and (Changes) -contains '1051 D_LED1 n=256 red=25 blue=24') "the marker moves: $((Changes) -join '|')"
        Assert ((Header 'D_LED1').leds -eq 60) 'the real size is still shown while counting'
        Assert ((Get-LightsConfig).headers[0].before -eq 60) 'the size to go back to is on disk'
        [void](Send @{ op = 'cancel' }); $l = Wait-Lights
        Assert (-not $l.error -and -not [GlassDeckLights]::Counting) "cancelled: $($l.error)"
        Assert ((Changes)[-2] -eq '1000 D_LED1 leds=60' -and (Changes)[-1] -eq '1101 mode=Static') "back to 60 and the board's effect: $((Changes) -join '|')"
        Update-Lights
        Assert (-not (Get-LightsConfig).headers[0].PSObject.Properties['before']) 'nothing left to go back to'

        # counting by eye, and keeping what was found
        [void](Send @{ op = 'find'; device = $board; zone = 'D_LED2'; at = 36 }); [void](Wait-Lights)
        [void](Send @{ op = 'set'; device = $board; zone = 'D_LED2'; leds = 36; name = 'AIO' }); $l = Wait-Lights
        Assert (-not $l.error -and (Header 'D_LED2').leds -eq 36 -and -not (Header 'D_LED2').empty -and (Header 'D_LED1').leds -eq 60) 'the counted size is kept, the other header untouched'
        Assert (-not ((Changes) -match 'REFUSED')) "OpenRGB took every change: $((Changes) -match 'REFUSED')"
    } finally { Stop-Fake $p }
    Write-Host "ok  headers set up, protocol $v"

    # OpenRGB comes back having lost the sizes
    $p = Start-Fake 'zero' $v
    try {
        [GlassDeckRgb]::ScanNow($port); Update-Lights; [void](Wait-Lights)
        Assert ((Header 'D_LED1').leds -eq 60 -and (Header 'D_LED2').leds -eq 36) 'lost sizes are set again'
    } finally { Stop-Fake $p }
    Write-Host "ok  lost sizes set again, protocol $v"
}

# sizes set in OpenRGB itself are kept, and shown as not checked
New-TestConfig
$p = Start-Fake 'sized' 6
try {
    [GlassDeckRgb]::ScanNow($port); Update-Lights; [void](Wait-Lights)
    $st = Get-LightsState
    Assert (-not (Changes).Count -and $st.unchecked -eq 1 -and $st.dark -eq 1 -and (Header 'D_LED1').leds -eq 60) 'a size from OpenRGB is left alone'
    # the PC went off while D_LED1 (60 LEDs) was being counted
    [void](Set-SavedHeader $board 'D_LED1' @{ before = 7 }); $script:LightsSeen = $null
    Update-Lights; [void](Wait-Lights); Update-Lights
    Assert ((Header 'D_LED1').leds -eq 7 -and -not (Find-SavedHeader $board 'D_LED1').PSObject.Properties['before']) 'an interrupted count goes back to the old size'
} finally { Stop-Fake $p }
Write-Host 'ok  existing sizes are kept'

New-TestConfig
$p = Start-Fake 'stubborn' 6
try {
    [GlassDeckRgb]::ScanNow($port)
    [void](Send @{ op = 'set'; device = $board; zone = 'D_LED1'; leds = 60 }); $l = Wait-Lights
    Assert ($l.error -match 'kept D_LED1 at 0') "a size that isn't taken is an error: $($l.error)"
    for ($i = 0; $i -lt 12; $i++) { Update-Lights; [void](Wait-Lights) }
    Assert (@((Changes) -match '^1000').Count -le 6) 'it stops trying after a few times'
} finally { Stop-Fake $p }
Write-Host "ok  a size OpenRGB doesn't take"

[void](Send @{ op = 'cancel' }); $l = Wait-Lights
Assert ($l.error) 'OpenRGB gone: an error, not a hang'
Remove-Item $log -ErrorAction SilentlyContinue

# the server's way in: returns at once, the scan runs on its own thread
$script:RgbPort = $port
$sw = [Diagnostics.Stopwatch]::StartNew()
$first = Get-LightsReport
Assert ($sw.ElapsedMilliseconds -lt 1000) "Get-LightsReport returns at once ($($sw.ElapsedMilliseconds) ms)"
for ($i = 0; $i -lt 50 -and $first.scanning; $i++) { Start-Sleep -Milliseconds 200; $first = Get-LightsReport }
Assert (-not $first.scanning -and $first.report) 'the scan finishes in the background'
Write-Host 'All lighting checks passed'
