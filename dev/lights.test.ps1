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

# the server's way in: returns at once, the scan runs on its own thread
$script:RgbPort = $port
$sw = [Diagnostics.Stopwatch]::StartNew()
$first = Get-LightsReport
Assert ($sw.ElapsedMilliseconds -lt 1000) "Get-LightsReport returns at once ($($sw.ElapsedMilliseconds) ms)"
for ($i = 0; $i -lt 50 -and $first.scanning; $i++) { Start-Sleep -Milliseconds 200; $first = Get-LightsReport }
Assert (-not $first.scanning -and $first.report) 'the scan finishes in the background'
Write-Host 'All lighting checks passed'
