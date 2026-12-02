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
Write-Host 'GlassDeck removed.' -ForegroundColor Green
Read-Host 'Press Enter to close'
