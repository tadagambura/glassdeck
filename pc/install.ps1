#Requires -Version 5.1
<#
  One-time GlassDeck setup. Right-click > Run with PowerShell (it asks for admin).
  - lets the tablet reach port 8787 on the home network only
  - starts GlassDeck hidden every time you log on (not as admin)
  - shows the PIN to type into the tablet
#>
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$server = Join-Path $here 'GlassDeck.ps1'

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    return
}

# Files from a downloaded ZIP are marked as unsafe; clear that for ours.
Get-ChildItem $here -File | Unblock-File -ErrorAction SilentlyContinue

# Port (from config if it exists already)
$port = 8787
$cfg = Join-Path $here 'config.json'
if (Test-Path $cfg) { $port = [int]((Get-Content $cfg -Raw | ConvertFrom-Json).port) }

Write-Host "Opening port $port to the home network..."
# Everyone may listen on this URL (SDDL, so it works in any Windows language)
& netsh http delete urlacl url="http://+:$port/" 2>$null | Out-Null
& netsh http add urlacl url="http://+:$port/" sddl="D:(A;;GX;;;WD)" | Out-Null
Get-NetFirewallRule -DisplayName 'GlassDeck' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
New-NetFirewallRule -DisplayName 'GlassDeck' -Direction Inbound -Protocol TCP -LocalPort $port `
    -RemoteAddress LocalSubnet -Action Allow -Profile Any | Out-Null

Write-Host 'Starting GlassDeck at every log-on...'
$action = New-ScheduledTaskAction -Execute 'powershell.exe' `
    -Argument "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$server`""
$trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName 'GlassDeck' -Action $action -Trigger $trigger -Principal $principal `
    -Settings $settings -Force | Out-Null

# Creates config.json and the PIN on first run
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $server -SelfTest | Out-Null
Stop-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue
Start-ScheduledTask -TaskName 'GlassDeck'

$pin = (Get-Content $cfg -Raw | ConvertFrom-Json).pin
$ips = @(Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' }).IPAddress
Write-Host ''
Write-Host '  GlassDeck is set up.' -ForegroundColor Green
Write-Host "  On the tablet, tap Find my PC, or type: $($ips -join ' or ')"
Write-Host "  PIN: $pin" -ForegroundColor Yellow
Write-Host ''
Read-Host 'Press Enter to close'
