# The fan and pump logic of pc/GlassDeck.ps1 against a pretend LibreHardwareMonitor
# and a pretend clock: restarts, sleep, and Control Center taking over.
$ErrorActionPreference = 'Stop'
$pc = Join-Path (Split-Path $PSScriptRoot -Parent) 'pc'
$src = [IO.File]::ReadAllText((Join-Path $pc 'GlassDeck.ps1'))
$from = $src.IndexOf('$script:CoolAt = [datetime]::MinValue')
$to = $src.IndexOf(". (Join-Path `$PSScriptRoot 'GlassDeck.HeatGuard.ps1')")
if ($from -lt 0 -or $to -lt $from) { throw 'Where is the cooling part of GlassDeck.ps1?' }
Add-Type -Path (Join-Path $pc 'GlassDeck.Native.cs') -ReferencedAssemblies System.Drawing -IgnoreWarnings
$slept = [GlassDeckNative]::SleptSeconds()
. ([scriptblock]::Create($src.Substring($from, $to - $from)))
. (Join-Path $pc 'GlassDeck.HeatGuard.ps1')
. (Join-Path $pc 'GlassDeck.FanReset.ps1')

$fan = '/lpc/it8689e/0/control/1'; $pump = '/lpc/it8689e/0/control/0'
function Get-Date { $script:Now }
function Save-Config { $script:Saves++ }
function Get-SensorProcess { if ($script:Lhm.up) { $script:Lhm.process } }
function Get-SleptSeconds { $script:Asleep }
function Get-Sensors {
    if (-not $script:Lhm.up) { return [pscustomobject]@{ ok = $false } }
    [pscustomobject]@{ ok = $true; cpuTemp = $script:Temp; gpuTemp = 40; controls = @(
        [pscustomobject]@{ id = $pump; name = 'CPU Fan'; pct = $script:Chip[$pump]; rpm = 2800 }
        [pscustomobject]@{ id = $fan; name = 'System Fan #2'; pct = $script:Chip[$fan]; rpm = $script:FanRpm }) }
}
# like the real one: a value it thinks is set already doesn't reach the chip
function Set-LhmControl([string]$id, $value) {
    if (-not $script:Lhm.up -or $script:Lhm.refuse) { throw 'no answer' }
    $script:Sent += , @($id, $value)
    if ($script:Lhm.set[$id] -eq $value) { return }
    $script:Lhm.set[$id] = $value
    $script:Chip[$id] = if ($null -eq $value) { 55 } else { $value }
}
function Reset-Board { $script:Chip = @{ $pump = 55; $fan = 55 } }
function Start-Lhm { $script:Lhm = @{ up = $true; refuse = $false; process = 1 + [int]$script:Lhm.process; set = @{} }; Reset-Board }
function Step([int]$times = 1) { for ($i = 0; $i -lt $times; $i++) { $script:Now = $script:Now.AddSeconds(2.5); Update-Cooling } }
function New-Pc {
    $script:Now = [datetime]'2026-12-08T12:00:00'; $script:Asleep = 100.0; $script:Temp = 50; $script:Saves = 0; $script:Sent = @(); $script:FanRpm = 900
    $script:CoolAt = [datetime]::MinValue; $script:CoolNote = $null
    foreach ($h in $script:CoolLast, $script:CoolWrote, $script:CoolDrift, $script:CoolNudge) { $h.Clear() }
    $script:FanChip = @{ process = 0; slept = $null; reset = $false; times = @() }
    $script:Config = [pscustomobject]@{ controls = [pscustomobject]@{ sensorsUrl = ''; fanProfiles = @(); cooling = [pscustomobject]@{ fanMode = 'quiet'; pumpMode = 'standard'; pumpIds = @($pump) } } }
    $script:Lhm = $null; Start-Lhm
    Step 4
    Same 'to begin with'
}
function Modes { $c = $script:Config.controls.cooling; "$($c.fanMode)/$($c.pumpMode)" }
function Check($what, $is, $want) { if ("$is" -ne "$want") { throw "FAILED: $what (is '$is', should be '$want')" }; Write-Host "ok: $what" }
function Same($when) {
    Check "$when the modes are kept" (Modes) 'quiet/standard'
    Check "$when the pump runs at its level" $script:Chip[$pump] 80
    Check "$when the fan follows its curve" $script:Chip[$fan] 34
}

Check 'Windows tells how long it slept' ($slept -is [double] -and $slept -gt -5) $true

New-Pc; Start-Lhm; Step 4
Same 'after a quick restart of the sensors'
Check 'nothing was saved' $script:Saves 0

New-Pc; $script:Lhm.up = $false; Step 5
Check 'while the sensors are away the heat guard keeps its fan' ($script:Guard.fans -join ',') $fan
Start-Lhm; Step 4
Same 'after the sensors were away'

New-Pc; $script:Lhm.up = $false; Step 2; Start-Lhm; $script:Lhm.refuse = $true; Step 1
Check 'while setting fails the heat guard keeps its fan' ($script:Guard.fans -join ',') $fan
$script:Lhm.refuse = $false; Step 4
Same 'after setting failed at first'

New-Pc; $script:Now = $script:Now.AddHours(8); $script:Asleep += 28800; Reset-Board; $script:Sent = @(); Step 4
Same 'after sleep, with the same sensor process,'
Check 'no header was handed to the board' @($script:Sent | Where-Object { $null -eq $_[1] }).Count 0

New-Pc; $script:Asleep += 28800; Reset-Board; $script:Temp = 90; Step 1
Check 'waking up hot puts the fan at 100' $script:Chip[$fan] 100

New-Pc; $script:Config.controls.cooling.pumpIds = @(); Step 1; Start-Lhm; $script:Config.controls.cooling.pumpMode = 'auto'; $script:PumpGuess = @(); Step 1
Check 'a CPU header that may be the pump stays at 50 or more' ($script:Chip[$pump] -ge 50) $true

New-Pc; $script:Chip[$fan] = 77; Step 3
Check 'a change by Control Center still hands the fans back' (Modes) 'auto/standard'
Check 'and leaves its speed alone' $script:Chip[$fan] 77

New-Pc; Start-Lhm; Step 2; $script:Chip[$fan] = 77; Step 5
Check 'also shortly after a restart' (Modes) 'auto/standard'
Check 'and then too its speed stays' $script:Chip[$fan] 77

New-Pc
for ($i = 0; $i -lt 8 -and (Modes) -eq 'quiet/standard'; $i++) { Start-Lhm; $script:Chip[$fan] = 77; $script:Chip[$pump] = 70; Step 3 }
Check 'restarts without end: it gives in at the fourth' $i 4
Check 'and hands both over' (Modes) 'auto/auto'

function Set-Modes($to) { $script:Config.controls.cooling.fanMode = $to; $script:Config.controls.cooling.pumpMode = $to }
function Handed-Back($when) {
    Check "$when the board has the fan" $script:Chip[$fan] 55
    Check "$when the board has the pump" $script:Chip[$pump] 55
    Check "$when nothing is left to do" ($script:CoolLast.Count + $script:CoolNudge.Count) 0
}
# here the chip kept our speeds through the sleep
New-Pc; $script:Asleep += 28800; Set-Modes 'auto'; Update-Cooling -Force
Handed-Back 'after a wake and Auto straight away'

New-Pc; $script:Asleep += 28800; $script:Lhm.refuse = $true; Step 1
Check 'both headers wait' $script:CoolNudge.Count 2
$script:Lhm.refuse = $false; Reset-Cooling
Handed-Back 'when GlassDeck stops while they wait'

foreach ($slept in 0, 28800) {
    New-Pc; $script:Asleep += $slept; $script:Lhm.refuse = $true; Set-Modes 'auto'; Update-Cooling -Force
    Check 'handing back failed, so the fan still has our speed' $script:Chip[$fan] 34
    Check 'and the heat guard still has it' ($script:Guard.fans -join ',') $fan
    $script:Lhm.refuse = $false; Step 1
    Handed-Back "after a second try (slept $slept s)"
}

New-Pc; $script:CoolNudge[$fan] = $true; $script:Chip[$fan] = 77; Step 4
Check 'a waiting fan that Control Center changed is let go' (Modes) 'auto/standard'
Check 'without handing it to the board' $script:Chip[$fan] 77

New-Pc; $script:Config.controls.cooling.pumpIds = @(); $script:PumpGuess = @($pump); $script:Asleep += 28800; $script:Lhm.refuse = $true; Step 1
$script:FanRpm = 2500; Step 1
Check 'a fast fan is not taken for the pump while headers wait' ($script:PumpGuess -join ',') $pump
Write-Host 'All cooling checks passed'
