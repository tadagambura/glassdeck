# Extra Display's part of the installer. Dot-source it, then call
#   Install-GlassDeckDisplay   from install.ps1, as administrator. Asks first.
#   Remove-GlassDeckDisplay    from uninstall.ps1, as administrator.
#
# What it adds, and Remove takes away again:
#   tools\ffmpeg                           makes the video (runs without admin rights)
#   Program Files\GlassDeck Display        the helper that adds the monitor, and its settings
#   Virtual Display Driver 25.7.23         in Windows' driver store
#   HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver   where the driver finds its settings
#   the task and the firewall rule "GlassDeck Display"

$DisplayName = 'GlassDeck Display'
$DisplayDir = Join-Path $env:ProgramFiles 'GlassDeck Display'
$DisplayKey = 'HKLM:\SOFTWARE\MikeTheTech\VirtualDisplayDriver'

# Fixed versions from the projects' own releases. The driver's file is called
# x86 but holds the 64-bit driver.
$DisplayFiles = @{
    ffmpeg = @{
        url    = 'https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip'
        sha256 = 'b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd'
    }
    driver = @{
        url    = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/25.7.23/VirtualDisplayDriver-x86.Driver.Only.zip'
        sha256 = 'e24210692b442b39af763536330ce78b423f19342b7a7792c26de3944e418b3a'
    }
}

function Get-DisplayFile([string]$which, [string]$to) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $f = $DisplayFiles[$which]
    Invoke-WebRequest -Uri $f.url -OutFile $to -UseBasicParsing
    if ((Get-FileHash -LiteralPath $to -Algorithm SHA256).Hash -ne $f.sha256) {
        Remove-Item -LiteralPath $to -Force
        throw "The download of $which isn't the file we expected, so it wasn't used."
    }
}

# The names (oem12.inf) under which Windows keeps this driver. Reads the files
# themselves, because pnputil's text depends on the Windows language.
function Get-DisplayDriverInf {
    @(Get-ChildItem (Join-Path $env:windir 'INF') -Filter 'oem*.inf' | Where-Object {
        (Get-Content -LiteralPath $_.FullName -Raw) -match '(?im)^\s*CatalogFile\s*=\s*MttVDD\.cat'
    } | ForEach-Object { $_.Name })
}

function Get-DisplayRecoveryText([string[]]$inf) {
    $delete = @($inf | ForEach-Object { "       pnputil /delete-driver $_ /uninstall /force" }) -join "`r`n"
    @"
GlassDeck Extra Display: if a screen stays black

The extra display only exists while the tablet is using it. Restarting the PC
always removes it.

1. On the tablet, press Stop. Or close the GlassDeck app and wait 15 seconds.
2. Still black? Press Windows + Ctrl + Shift + B. That restarts the graphics.
3. Still black? Press Windows + P, then P again until the picture is back, and Enter.
4. Still black? Hold the PC's power button until it's off, then turn it on.

To remove Extra Display for good:

  Run uninstall.ps1 in GlassDeck's pc folder. That removes all of GlassDeck;
  install.cmd puts the rest back if you answer No to Extra Display.

To remove only the driver, also when Windows doesn't start normally:

  1. For safe mode: on the sign-in screen, hold Shift and choose Power > Restart.
     Then Troubleshoot > Advanced options > Startup Settings > Restart, and press 4.
  2. Right-click the Start button and choose Terminal (Admin).
  3. Type this and press Enter:
$delete
  4. Restart the PC.

The driver is Virtual Display Driver 25.7.23 by VirtualDrivers (MIT licence):
https://github.com/VirtualDrivers/Virtual-Display-Driver
"@
}

function Confirm-GlassDeckDisplay {
    Write-Host ''
    Write-Host '  Extra Display (optional)' -ForegroundColor Cyan
    Write-Host '  Turns the tablet into one more monitor for this PC.'
    Write-Host '  It needs a display driver that is not made by Microsoft or GlassDeck:'
    Write-Host '    Virtual Display Driver 25.7.23, free and open source, signed by SignPath Foundation.'
    Write-Host '    https://github.com/VirtualDrivers/Virtual-Display-Driver'
    Write-Host '  Windows may ask about it as well. The download is about 120 MB.'
    Write-Host '  On another PC, a bug in this driver once left the real monitor black until it was reset.'
    Write-Host '  If that happens, restart the PC: the extra display is always gone after a restart.'
    Write-Host '  Everything else in GlassDeck works without it.'
    Write-Host ''
    do { $a = (Read-Host '  Install the driver and turn on Extra Display? Type yes or no').Trim() } until ($a -match '^(y|yes|n|no)$')
    $a -match '^y'
}

# Returns notes for the end of the installer. -Agreed skips the question and is
# for CI only: on a person's PC, the person answers.
function Install-GlassDeckDisplay([string]$Here = $PSScriptRoot, [string]$User = "$env:USERDOMAIN\$env:USERNAME", [switch]$Agreed) {
    if (-not [Environment]::Is64BitOperatingSystem -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -or [Environment]::OSVersion.Version.Build -lt 19041) {
        return 'Extra Display needs 64-bit Windows 10 (2004) or newer, so it was left out.'
    }
    $set = (Get-ItemProperty $DisplayKey -ErrorAction SilentlyContinue).VDDPATH
    $mine = $set -and $set -eq $DisplayDir
    if (-not $mine -and ($set -or @(Get-DisplayDriverInf).Count)) {
        return 'Virtual Display Driver is already on this PC from another program. Extra Display was left out, so that one keeps working.'
    }
    if (-not $Agreed -and -not (Confirm-GlassDeckDisplay)) {
        if ($mine) { Remove-GlassDeckDisplay; return 'Extra Display was removed.' }
        return 'Extra Display is off. Run install.cmd again if you want it later.'
    }
    $tmp = Join-Path $DisplayDir 'setup'
    try {
        Write-Host 'Setting up Extra Display...'
        Stop-DisplayHelper
        # Everything that runs as admin stays in Program Files from the start,
        # so no other program can swap a file between the check and its use.
        New-Item -ItemType Directory -Force $tmp | Out-Null

        $ffDir = Join-Path (Split-Path $Here -Parent) 'tools\ffmpeg'
        if (-not (Test-Path (Join-Path $ffDir 'ffmpeg.exe'))) {
            $zip = Join-Path $tmp 'ffmpeg.zip'
            Get-DisplayFile 'ffmpeg' $zip
            Expand-Archive -LiteralPath $zip (Join-Path $tmp 'ffmpeg') -Force
            New-Item -ItemType Directory -Force $ffDir | Out-Null
            Get-ChildItem (Join-Path $tmp 'ffmpeg') -Recurse -Include 'ffmpeg.exe', 'LICENSE*' | Copy-Item -Destination $ffDir -Force
        }

        # the settings first: the driver reads where they are when it starts
        New-Item $DisplayKey -Force | Out-Null
        Set-ItemProperty $DisplayKey VDDPATH $DisplayDir

        $zip = Join-Path $tmp 'driver.zip'
        Get-DisplayFile 'driver' $zip
        Expand-Archive -LiteralPath $zip (Join-Path $tmp 'driver') -Force
        $cat = @(Get-ChildItem (Join-Path $tmp 'driver') -Recurse -Filter '*.cat')[0].FullName
        $sig = Get-AuthenticodeSignature -LiteralPath $cat
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=SignPath Foundation,') { throw "The driver's signature isn't valid on this PC." }
        $inf = @(Get-ChildItem (Join-Path $tmp 'driver') -Recurse -Filter 'MttVDD.inf')[0].FullName
        Write-Host '  If Windows asks about this device software, choose Install to go on.'
        $out = & "$env:windir\System32\pnputil.exe" /add-driver $inf 2>&1 | Out-String
        $oem = @(Get-DisplayDriverInf)
        if (-not $oem.Count) { throw "Windows didn't accept the driver. $($out.Trim())" }

        $exe = Join-Path $DisplayDir 'GlassDeckDisplay.exe'
        Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue
        Add-Type -Path (Join-Path $Here 'GlassDeck.DisplayHelper.cs') -ReferencedAssemblies System.Core -OutputAssembly $exe -OutputType WindowsApplication

        # Started by GlassDeck when the tablet asks, with admin rights, without a question each time.
        $sid = (New-Object Security.Principal.NTAccount $User).Translate([Security.Principal.SecurityIdentifier]).Value
        $a = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $DisplayDir
        $p = New-ScheduledTaskPrincipal -UserId $User -LogonType Interactive -RunLevel Highest
        $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances Parallel
        Register-ScheduledTask -TaskName $DisplayName -Action $a -Principal $p -Settings $s -Force | Out-Null
        # this user may start it and look at it, not change it
        $svc = New-Object -ComObject Schedule.Service
        $svc.Connect()
        $svc.GetFolder('\').GetTask($DisplayName).SetSecurityDescriptor("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;$sid)", 0)

        Get-NetFirewallRule -DisplayName $DisplayName -ErrorAction SilentlyContinue | Remove-NetFirewallRule
        New-NetFirewallRule -DisplayName $DisplayName -Direction Inbound -Protocol TCP -LocalPort 8789 `
            -RemoteAddress LocalSubnet -Action Allow -Profile Any | Out-Null

        $text = Get-DisplayRecoveryText $oem
        $note = Join-Path (Split-Path $Here -Parent) 'If a screen stays black.txt'
        foreach ($f in $note, (Join-Path $DisplayDir 'If a screen stays black.txt')) { Set-Content -LiteralPath $f -Value $text -Encoding UTF8 }
        Write-Host ''
        Write-Host $text
        Write-Host ''
        Write-Host '  Extra Display is ready.' -ForegroundColor Green
        "If a screen ever stays black, restart the PC. The steps are in: $note"
    } catch {
        $why = $_.Exception.Message
        try { Remove-GlassDeckDisplay } catch { $why += " Cleaning up failed too: $($_.Exception.Message)" }
        "Couldn't set up Extra Display: $why"
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# Ends the helper, which takes the monitor with it.
function Stop-DisplayHelper {
    Stop-ScheduledTask -TaskName $DisplayName -ErrorAction SilentlyContinue
    Get-Process GlassDeckDisplay -ErrorAction SilentlyContinue | Stop-Process -Force
    for ($i = 0; $i -lt 20 -and (Get-Process GlassDeckDisplay -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
}

function Remove-GlassDeckDisplay {
    Stop-DisplayHelper
    Unregister-ScheduledTask -TaskName $DisplayName -Confirm:$false -ErrorAction SilentlyContinue
    Get-NetFirewallRule -DisplayName $DisplayName -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    # only our own copy of the driver: the key says whose settings it uses
    if ((Get-ItemProperty $DisplayKey -ErrorAction SilentlyContinue).VDDPATH -eq $DisplayDir) {
        $pnp = "$env:windir\System32\pnputil.exe"
        # Windows remembers the display it knew, also when it's gone
        Get-PnpDevice -InstanceId 'SWD\GLASSDECK\*' -ErrorAction SilentlyContinue | ForEach-Object { & $pnp /remove-device $_.InstanceId 2>&1 | Out-Null }
        foreach ($inf in Get-DisplayDriverInf) { & $pnp /delete-driver $inf /uninstall /force 2>&1 | Out-Null }
        $left = @(Get-DisplayDriverInf)
        if ($left.Count) { Write-Warning "Windows still has the display driver ($($left -join ', ')). Restart the PC and run this again." }
        else {
            Remove-Item $DisplayKey -Recurse -Force
            $maker = Split-Path $DisplayKey
            if (-not @(Get-ChildItem $maker).Count) { Remove-Item $maker -Force }
        }
    }
    if (Test-Path -LiteralPath $DisplayDir) { Remove-Item -LiteralPath $DisplayDir -Recurse -Force }
    Remove-Item -LiteralPath (Join-Path (Split-Path $PSScriptRoot -Parent) 'If a screen stays black.txt') -Force -ErrorAction SilentlyContinue
}
