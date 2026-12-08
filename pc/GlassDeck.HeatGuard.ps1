<#
  One thread answers the tablet and runs the fan curves, so a slow request
  (an app opening, a sound downloading) holds the curves up. This guard has a
  thread of its own and one job: while the tablet drives the fans and the
  curves haven't run for a few seconds, it still applies the "this hot means
  100 %" rule. It never touches the pump, or a fan the board is in charge of.
#>
$script:Guard = [hashtable]::Synchronized(@{
    beat    = [datetime]::UtcNow        # when the curves last ran
    fans    = @()                       # headers the tablet drives, without the pump
    source  = 'max'                     # what the curve follows: cpu, gpu or the hotter one
    hot     = 85
    url     = ''
    stop    = $false
    boosted = [hashtable]::Synchronized(@{})    # header -> % the guard set
})
$script:GuardShell = $null

$script:GuardLoop = {
    param($Guard)
    $script:Config = [pscustomobject]@{ controls = [pscustomobject]@{ sensorsUrl = $Guard.url } }
    while (-not $Guard.stop) {
        Start-Sleep -Milliseconds 500
        try {
            if (-not @($Guard.fans).Count -or ([datetime]::UtcNow - $Guard.beat).TotalSeconds -lt 3) { continue }
            $s = Get-Sensors
            if (-not $s.ok) { continue }
            $hottest = (@($s.cpuTemp, $s.gpuTemp) | Where-Object { $null -ne $_ } | Measure-Object -Maximum).Maximum
            $t = switch ($Guard.source) { 'cpu' { $s.cpuTemp } 'gpu' { $s.gpuTemp } default { $hottest } }
            if ($null -eq $t) { $t = $hottest }
            if ($null -eq $t -or $t -lt $Guard.hot) { continue }
            foreach ($id in @($Guard.fans)) {
                if ($Guard.stop -or $Guard.boosted[$id] -eq 100) { continue }
                # 99 = it may or may not have arrived, so the curves send their own value again
                try { Set-LhmControl $id 100; $Guard.boosted[$id] = 100 } catch { $Guard.boosted[$id] = 99 }
            }
        } catch { }
    }
}

function Start-HeatGuard {
    $script:Guard.url = [string]$script:Config.controls.sensorsUrl
    $script:Guard.hot = $HotLimit
    $iss = [Management.Automation.Runspaces.InitialSessionState]::CreateDefault()
    foreach ($f in 'Pick', 'ConvertTo-Number', 'Get-Sensors', 'Set-LhmControl') {
        $iss.Commands.Add((New-Object Management.Automation.Runspaces.SessionStateFunctionEntry $f, (Get-Command $f -CommandType Function).Definition))
    }
    $rs = [runspacefactory]::CreateRunspace($iss)
    $rs.Open()
    $script:GuardShell = [powershell]::Create()
    $script:GuardShell.Runspace = $rs
    [void]$script:GuardShell.AddScript($script:GuardLoop.ToString()).AddArgument($script:Guard)
    [void]$script:GuardShell.BeginInvoke()
}

# Waits for the guard to finish what it's sending, so nothing is set after
# the fans go back to the BIOS.
function Stop-HeatGuard {
    $script:Guard.stop = $true
    if (-not $script:GuardShell) { return }
    try { $script:GuardShell.Stop(); $script:GuardShell.Runspace.Dispose(); $script:GuardShell.Dispose() } catch { }
    $script:GuardShell = $null
}

# What the guard set counts as ours: the curves settle it down from there, or
# hand it back if the mode changed meanwhile.
function Receive-HeatGuard {
    $script:Guard.beat = [datetime]::UtcNow
    $b = $script:Guard.boosted.Clone()
    foreach ($id in $b.Keys) {
        $script:Guard.boosted.Remove($id)
        $script:CoolLast[$id] = $b[$id]
        $script:CoolWrote[$id] = @(@($script:CoolWrote[$id] | Where-Object { $_ }) + , @((Get-Date), 100))
    }
}

# Tells the guard which headers it may speed up.
function Send-HeatGuard($pumps, [string]$source) {
    $script:Guard.source = $source
    # also one that is still waiting to be set again (GlassDeck.FanReset.ps1)
    $script:Guard.fans = @(@($script:CoolLast.Keys) + @($script:CoolNudge.Keys) | Select-Object -Unique | Where-Object { $pumps -notcontains $_ })
    $script:Guard.beat = [datetime]::UtcNow
}
