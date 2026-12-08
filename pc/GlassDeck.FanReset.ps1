<#
  When LibreHardwareMonitor starts again, or the PC wakes from sleep, the fans
  and the pump can be back at the board's own speeds. That isn't someone else
  taking over, so the chosen modes are applied again instead of given up.
  Dot-sourced by GlassDeck.ps1; Update-Cooling calls these.
#>
$script:FanChip = @{ process = 0; slept = $null; reset = $false; times = @() }
# Headers that are still ours but not in CoolLast: they have to be set again, even
# to the same value, or handed back to the board.
$script:CoolNudge = @{}

function Get-SensorProcess { @(Get-Process LibreHardwareMonitor -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) }
function Get-SleptSeconds { [GlassDeckNative]::SleptSeconds() }

# Every time, before the readings are looked at.
function Watch-FanChip {
    $c = $script:FanChip
    $ids = @(Get-SensorProcess)
    if ($ids.Count -and $ids -notcontains $c.process) {
        if ($c.process) { $c.reset = $true }
        $c.process = $ids[0]
    }
    $slept = [double](Get-SleptSeconds)
    if ($null -ne $c.slept -and $slept - $c.slept -gt 5) { $c.reset = $true }
    $c.slept = $slept
}

# Once the sensors answer again: forget what was set, so it's all set anew.
# At most 3 times in 10 minutes. After that a different speed counts as someone
# else's again, or this could fight GIGABYTE Control Center without end.
function Clear-CoolingAfterReset {
    $c = $script:FanChip
    if (-not $c.reset) { return }
    $c.reset = $false
    if (-not $script:CoolLast.Count) { return }
    $c.times = @($c.times | Where-Object { ((Get-Date) - $_).TotalMinutes -lt 10 })
    if ($c.times.Count -ge 3) { return }
    $c.times = @($c.times) + (Get-Date)
    foreach ($id in @($script:CoolLast.Keys)) { $script:CoolNudge[$id] = $true }
    $script:CoolLast.Clear(); $script:CoolWrote.Clear(); $script:CoolDrift.Clear()
}

# LibreHardwareMonitor ignores a value it thinks is set already. The one next to
# it makes it write to the chip, without handing the header back in between.
function Set-FanAgain([string]$id, [int]$want) {
    if (-not $script:CoolNudge.ContainsKey($id)) { return }
    Set-LhmControl $id $(if ($want -ge 100) { 99 } else { $want + 1 })
}

# Back to the board, if it's ours. When that fails it stays ours, so the next
# round tries again; a header must not keep a fixed speed with no curve behind it.
function Undo-FanControl([string]$id) {
    if (-not $script:CoolLast.ContainsKey($id) -and -not $script:CoolNudge.ContainsKey($id)) { return }
    $script:CoolLast.Remove($id)
    $script:CoolNudge[$id] = $true
    Set-LhmControl $id $null
    $script:CoolNudge.Remove($id)
}
