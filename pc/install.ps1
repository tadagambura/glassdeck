#Requires -Version 5.1
<#
  One-time GlassDeck setup. Right-click > Run with PowerShell (it asks for admin).
  - lets the tablet reach port 8787 on the home network only
  - starts GlassDeck hidden every time you log on (not as admin)
  - shows the PIN to type into the tablet
  - installs and starts the free helpers the tablet uses, bound to this PC only:
      LibreHardwareMonitor  temperatures, fan speeds, fan modes and the AIO pump
      OpenRGB               lighting (fans, RAM, motherboard, graphics card)
  - offers VB-CABLE, a virtual microphone, so friends hear the soundboard
  - offers Extra Display (the tablet as one more monitor), which needs a driver
  Pass -NoExtras to skip the helpers, VB-CABLE and Extra Display.
  An older GlassDeck in another folder is updated there (install.update.ps1);
  -OldVersion is where that put the copy of the old one.
#>
param([switch]$NoExtras, [string]$OldVersion)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$server = Join-Path $here 'GlassDeck.ps1'

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $extra = if ($NoExtras) { ' -NoExtras' } else { '' }
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`"$extra"
    return
}

. (Join-Path $here 'install.update.ps1')
try {
    $update = Update-GlassDeck $here
    # Off while LibreHardwareMonitor restarts below: a running server would take the
    # board's own fan and pump speeds for someone else's choice, and save that.
    if (-not $update) { Stop-GlassDeck $here }
}
catch {
    Write-Host "  $($_.Exception.Message)" -ForegroundColor Red
    Read-Host 'Press Enter to close' | Out-Null
    exit 1
}
if ($update) {
    try { & (Join-Path $update.Pc 'install.ps1') -NoExtras:$NoExtras -OldVersion $update.Old }
    catch {
        Write-Host "  The new version is in place, but setting it up stopped: $($_.Exception.Message)" -ForegroundColor Red
        if ($update.Old) { Write-Host "  Run install.cmd again, or double-click 'Go back to this version' in $($update.Old)" }
        Start-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue
        Read-Host 'Press Enter to close' | Out-Null
        exit 1
    }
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

# ------------------------------------------------------------- helpers
$tools = Join-Path (Split-Path $here -Parent) 'tools'
$user = "$env:USERDOMAIN\$env:USERNAME"
$notes = New-Object System.Collections.ArrayList

function Get-Download([string]$url, [string]$to) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $url -OutFile $to -UseBasicParsing
}

# Starts $exe at every log-on with admin rights (both helpers need them to
# reach the fan and lighting chips), without a UAC prompt each time.
function Register-Helper([string]$name, [string]$exe, [string]$arguments) {
    $a = if ($arguments) { New-ScheduledTaskAction -Execute $exe -Argument $arguments -WorkingDirectory (Split-Path $exe) }
         else { New-ScheduledTaskAction -Execute $exe -WorkingDirectory (Split-Path $exe) }
    $t = New-ScheduledTaskTrigger -AtLogOn -User $user
    $p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
    Register-ScheduledTask -TaskName $name -Action $a -Trigger $t -Principal $p -Settings $settings -Force | Out-Null
    # it only talks to this PC; keep the rest of the network out too
    Get-NetFirewallRule -DisplayName $name -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    New-NetFirewallRule -DisplayName $name -Direction Inbound -Program $exe -Action Block -Profile Any | Out-Null
    Stop-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    Start-ScheduledTask -TaskName $name
}

if (-not $NoExtras) {
    # LibreHardwareMonitor: its web server answers on 127.0.0.1 only
    Write-Host 'Setting up LibreHardwareMonitor (temperatures, fans, AIO pump)...'
    try {
        $lhmDir = Join-Path $tools 'LibreHardwareMonitor'
        $lhmExe = Join-Path $lhmDir 'LibreHardwareMonitor.exe'
        Get-Process LibreHardwareMonitor -ErrorAction SilentlyContinue | ForEach-Object {
            if ($_.Path -and $_.Path -ne $lhmExe) { [void]$notes.Add("Another LibreHardwareMonitor was running from $($_.Path). GlassDeck uses its own copy now; turn off 'Run On Windows Startup' in the old one.") }
            Stop-Process -Id $_.Id -Force
        }
        if (-not (Test-Path $lhmExe)) {
            New-Item -ItemType Directory -Force $lhmDir | Out-Null
            $zip = Join-Path $env:TEMP 'LibreHardwareMonitor.zip'
            Get-Download 'https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/latest/download/LibreHardwareMonitor.zip' $zip
            Expand-Archive $zip $lhmDir -Force
            Remove-Item $zip
            Get-ChildItem $lhmDir -Recurse -File | Unblock-File -ErrorAction SilentlyContinue
        }
        $want = [ordered]@{
            runWebServerMenuItem = 'true'; listenerIp = '127.0.0.1'; listenerPort = '8085'
            startMinMenuItem = 'true'; minTrayMenuItem = 'true'; minCloseMenuItem = 'true'
            cpuMenuItem = 'true'; gpuMenuItem = 'true'; mainboardMenuItem = 'true'; fanControllerMenuItem = 'true'
            ramMenuItem = 'true'; hddMenuItem = 'true'; nicMenuItem = 'true'
        }
        $file = Join-Path $lhmDir 'LibreHardwareMonitor.config'
        $xml = New-Object Xml.XmlDocument
        if (Test-Path $file) { $xml.Load($file) } else { $xml.LoadXml('<?xml version="1.0" encoding="utf-8"?><configuration><appSettings /></configuration>') }
        $app = $xml.SelectSingleNode('/configuration/appSettings')
        foreach ($k in $want.Keys) {
            $n = $app.SelectSingleNode("add[@key='$k']")
            if (-not $n) { $n = $xml.CreateElement('add'); $n.SetAttribute('key', $k); [void]$app.AppendChild($n) }
            $n.SetAttribute('value', $want[$k])
        }
        $xml.Save($file)
        Register-Helper 'GlassDeck Sensors' $lhmExe ''
        $up = $false
        for ($i = 0; $i -lt 30 -and -not $up; $i++) {
            Start-Sleep -Seconds 1
            try { $null = Invoke-WebRequest 'http://127.0.0.1:8085/data.json' -UseBasicParsing -TimeoutSec 2; $up = $true } catch { }
        }
        if ($up) { Write-Host '  Sensors are live.' -ForegroundColor Green }
        else { [void]$notes.Add("LibreHardwareMonitor didn't answer yet. If temperatures stay empty, open it from the tray once.") }
    } catch {
        [void]$notes.Add("Couldn't set up LibreHardwareMonitor: $($_.Exception.Message)")
    }

    # OpenRGB: the colour wheel on the tablet drives it through its SDK server
    Write-Host 'Setting up OpenRGB (lighting)...'
    try {
        $orgbExe = Join-Path $env:ProgramFiles 'OpenRGB\OpenRGB.exe'
        if (-not (Test-Path $orgbExe) -and (Get-Command winget -ErrorAction SilentlyContinue)) {
            & winget install --id OpenRGB.OpenRGB -e --silent --scope machine --accept-package-agreements --accept-source-agreements | Out-Null
        }
        if (-not (Test-Path $orgbExe)) {
            $msi = Join-Path $env:TEMP 'OpenRGB.msi'
            Get-Download 'https://github.com/CalcProgrammer1/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.msi' $msi
            Start-Process msiexec.exe -ArgumentList "/i `"$msi`" /qn /norestart" -Wait
            Remove-Item $msi -ErrorAction SilentlyContinue
        }
        $orgbArgs = '--server --server-host 127.0.0.1 --startminimized'
        if (Test-LightingRunning $orgbExe $orgbArgs) {
            Write-Host '  Lighting is running already.' -ForegroundColor Green
        } elseif (Test-Path $orgbExe) {
            Get-Process OpenRGB -ErrorAction SilentlyContinue | Stop-Process -Force
            Register-Helper 'GlassDeck Lighting' $orgbExe $orgbArgs
            Write-Host '  Lighting is ready.' -ForegroundColor Green
        } else { [void]$notes.Add("OpenRGB didn't install. Lighting won't work until it's at $orgbExe.") }
    } catch {
        [void]$notes.Add("Couldn't set up OpenRGB: $($_.Exception.Message)")
    }

    # GIGABYTE Control Center drives the same fan and lighting chips
    $gcc = @("$env:ProgramFiles\GIGABYTE\Control Center", "${env:ProgramFiles(x86)}\GIGABYTE\Control Center") | Where-Object { Test-Path $_ }
    if ($gcc) {
        [void]$notes.Add('GIGABYTE Control Center is installed. Both can stay: whoever changed the fans or lights last is in charge, and the tablet backs off when Control Center changes a fan. GIGABYTE mode on the tablet uses your Smart Fan profiles.')
    }
}

# Creates config.json and the PIN on first run
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $server -SelfTest | Out-Null
# Before the questions: GlassDeck runs even if someone closes this window there
Start-ScheduledTask -TaskName 'GlassDeck'

if (-not $NoExtras) {
    # VB-CABLE, so friends hear the soundboard: asks first
    try {
        . (Join-Path $here 'install.sound.ps1')
        Install-SoundCable $here $notes
    } catch {
        [void]$notes.Add("Couldn't set up VB-CABLE: $($_.Exception.Message)")
    }

    # Extra Display: asks first, because it needs a driver
    try {
        . (Join-Path $here 'install.display.ps1')
        foreach ($n in @(Install-GlassDeckDisplay -Here $here -User $user)) { [void]$notes.Add($n) }
    } catch {
        [void]$notes.Add("Couldn't set up Extra Display: $($_.Exception.Message)")
    }
}

if ($OldVersion) { [void]$notes.Add("The old version is in $OldVersion. If something doesn't work, double-click 'Go back to this version' there.") }
if (-not (Wait-GlassDeck $here)) { [void]$notes.Add("GlassDeck doesn't answer yet. Restart the PC. If that doesn't help, run start.cmd in $here to see why.") }

$pin = (Get-Content $cfg -Raw | ConvertFrom-Json).pin
$ips = @(Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' }).IPAddress
Write-Host ''
Write-Host '  GlassDeck is set up.' -ForegroundColor Green
Write-Host "  On the tablet, tap Find my PC, or type: $($ips -join ' or ')"
Write-Host "  PIN: $pin" -ForegroundColor Yellow
Write-Host ''
foreach ($n in $notes) { Write-Host "  ! $n" -ForegroundColor DarkYellow; Write-Host '' }
Read-Host 'Press Enter to close'
