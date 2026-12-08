#Requires -Version 5.1
# Removes what install.ps1 set up. Leaves config.json (his layout) in place.
$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    return
}
$port = 8787
$cfg = Join-Path $PSScriptRoot 'config.json'
if (Test-Path $cfg) { $port = [int]((Get-Content $cfg -Raw | ConvertFrom-Json).port) }

Stop-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName 'GlassDeck' -Confirm:$false -ErrorAction SilentlyContinue
Get-NetFirewallRule -DisplayName 'GlassDeck' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
& netsh http delete urlacl url="http://+:$port/" | Out-Null
foreach ($t in 'GlassDeck Sensors', 'GlassDeck Lighting') {
    Stop-ScheduledTask -TaskName $t -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName $t -Confirm:$false -ErrorAction SilentlyContinue
    Get-NetFirewallRule -DisplayName $t -ErrorAction SilentlyContinue | Remove-NetFirewallRule
}
# apps that PC audio turned down get their own volume back
$volumes = Join-Path $PSScriptRoot 'app-volumes.txt'
if (Test-Path $volumes) {
    try {
        Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Audio.cs'), (Join-Path $PSScriptRoot 'GlassDeck.Mix.cs') -IgnoreWarnings
        (New-Object GlassDeckPcLevel (New-Object GlassDeckWindowsApps), $volumes).Tick()
    } catch { }
    if (Test-Path $volumes) { Write-Host 'Some apps were closed and may still be quiet: turn them up in Settings > System > Sound > Volume mixer.' -ForegroundColor DarkYellow }
}
# Extra Display: its driver, task, helper and firewall rule
. (Join-Path $PSScriptRoot 'install.display.ps1')
try { Remove-GlassDeckDisplay } catch { Write-Warning "Extra Display wasn't removed completely: $($_.Exception.Message)" }
# fans go back to the BIOS curves when LibreHardwareMonitor closes
Get-Process LibreHardwareMonitor, OpenRGB -ErrorAction SilentlyContinue | Stop-Process -Force
Write-Host 'GlassDeck removed. OpenRGB stays installed; remove it in Settings > Apps if you like.' -ForegroundColor Green
Read-Host 'Press Enter to close'
