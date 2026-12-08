# Updating an older GlassDeck. Dot-sourced by install.ps1 and go-back.ps1.
#
# The new version comes as a ZIP in a folder of its own. The old one is updated
# where it is, so config.json, the helpers in ..\tools and the tasks stay put:
#   1. find it, through its log-on task or the running server
#   2. stop it and copy its pc folder to "GlassDeck <version> (before update)"
#   3. copy the new files over the old ones, never config.json
# "Go back to this version.cmd" in that copy undoes it.

# What the person at the PC made, or the server wrote: never part of a version.
function Test-GlassDeckOwnFile([string]$name) {
    ($name -like 'config*.json' -and $name -ne 'config.default.json') -or $name -like '*.log' -or
    $name -like 'app-volumes.txt*' -or $name -eq 'sound-before.json'
}

function Get-GlassDeckVersion([string]$pc) {
    $m = Select-String -LiteralPath (Join-Path $pc 'GlassDeck.ps1') -Pattern "^\`$Version = '([0-9.]+)'" | Select-Object -First 1
    if ($m) { $m.Matches[0].Groups[1].Value } else { 'old version' }
}

function Get-GlassDeckServers {
    Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" |
        Where-Object { $_.CommandLine -match '-File\s+"?([^"]+\\GlassDeck\.ps1)' -and $_.ProcessId -ne $PID }
}

# The pc folder GlassDeck starts from, or nothing when it isn't on this PC.
function Find-GlassDeck {
    $lines = @(Get-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue | ForEach-Object { $_.Actions } | ForEach-Object { $_.Arguments }) +
             @(Get-GlassDeckServers | ForEach-Object { $_.CommandLine })
    foreach ($l in $lines) {
        if ($l -match '-File\s+"?([^"]+\\GlassDeck\.ps1)' -and (Test-Path -LiteralPath $Matches[1])) {
            return (Split-Path ([IO.Path]::GetFullPath($Matches[1])) -Parent)
        }
    }
}

function Stop-GlassDeck([string]$pc) {
    Stop-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue
    $server = Join-Path $pc 'GlassDeck.ps1'
    for ($i = 0; $i -lt 20; $i++) {
        $left = @(Get-GlassDeckServers | Where-Object { $_.CommandLine.IndexOf($server, [StringComparison]::OrdinalIgnoreCase) -ge 0 })
        if (-not $left) { return }
        if ($i -ge 4) { $left | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }
        Start-Sleep -Milliseconds 500
    }
    throw 'The running GlassDeck did not stop. Restart the PC and try again.'
}

# The files of a version, as paths below its pc folder.
function Get-GlassDeckFiles([string]$pc) {
    $pc = [IO.Path]::GetFullPath($pc).TrimEnd('\')
    Get-ChildItem -LiteralPath $pc -Recurse -File -Force |
        Where-Object { -not (Test-GlassDeckOwnFile $_.Name) } |
        ForEach-Object { $_.FullName.Substring($pc.Length + 1) }
}

function Test-SameFile([string]$a, [string]$b) {
    (Test-Path -LiteralPath $b) -and (Get-FileHash -LiteralPath $a).Hash -eq (Get-FileHash -LiteralPath $b).Hash
}

# .NET, because Copy-Item reads [ and ] in some paths as wildcards
function Copy-GlassDeckFiles([string]$from, [string]$to, [string[]]$files) {
    foreach ($f in $files) {
        $target = Join-Path $to $f
        [void][IO.Directory]::CreateDirectory((Split-Path $target -Parent))
        [IO.File]::Copy((Join-Path $from $f), $target, $true)
        if (-not (Test-SameFile (Join-Path $from $f) $target)) { throw "$f was not copied correctly." }
    }
}

# Puts back what differs, one file at a time: a file that can't be written now
# (that may be why the update failed) is usually still the old one.
function Restore-GlassDeckFiles([string]$from, [string]$to, [string[]]$files) {
    foreach ($f in $files) {
        try { if (-not (Test-SameFile (Join-Path $from $f) (Join-Path $to $f))) { Copy-GlassDeckFiles $from $to @($f) } }
        catch { $f }
    }
}

# OpenRGB's settings (header sizes, profiles) of the user its task runs as.
function Get-LightingSettings {
    $t = Get-ScheduledTask -TaskName 'GlassDeck Lighting' -ErrorAction SilentlyContinue
    if (-not $t) { return }
    try {
        $id = [string]$t.Principal.UserId
        $sid = if ($id -like 'S-1-*') { $id } else { (New-Object Security.Principal.NTAccount $id).Translate([Security.Principal.SecurityIdentifier]).Value }
        $userDir = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$sid").ProfileImagePath
    } catch { return }
    $dir = Join-Path $userDir 'AppData\Roaming\OpenRGB'
    if (Test-Path -LiteralPath $dir) { $dir }
}

# True when OpenRGB already runs the way install.ps1 would start it. Starting it
# again would lose the colours: it doesn't load the last ones by itself.
function Test-LightingRunning([string]$exe, [string]$arguments) {
    $a = @(Get-ScheduledTask -TaskName 'GlassDeck Lighting' -ErrorAction SilentlyContinue | ForEach-Object { $_.Actions })
    if ($a.Count -ne 1 -or $a[0].Execute -ne $exe -or $a[0].Arguments -ne $arguments) { return $false }
    if (-not @(Get-Process OpenRGB -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })) { return $false }
    $c = New-Object Net.Sockets.TcpClient
    try { $c.Connect('127.0.0.1', 6742); $true } catch { $false } finally { $c.Close() }
}

# Updates the GlassDeck that is on this PC with the version in $Here. Returns
# its pc folder and the copy of the old version, or nothing when there is no
# other one: a first install, or the installer run again where GlassDeck lives.
function Update-GlassDeck([string]$Here) {
    $Here = [IO.Path]::GetFullPath($Here).TrimEnd('\')
    $pc = Find-GlassDeck
    if (-not $pc) { return }
    if ($pc -eq $Here) {
        # unpacked over the old version: there is no copy of that, but its settings can have one
        $config = Join-Path $pc 'config.json'
        $keep = Join-Path $pc 'config.before-update.json'
        if ((Test-Path -LiteralPath $config) -and -not (Test-Path -LiteralPath $keep) -and
            -not (Get-Content -LiteralPath $config -Raw -Encoding UTF8 | ConvertFrom-Json).pcId) { [IO.File]::Copy($config, $keep) }
        return
    }
    $new = @(Get-GlassDeckFiles $Here)
    if (-not @($new | Where-Object { -not (Test-SameFile (Join-Path $Here $_) (Join-Path $pc $_)) })) {
        return [pscustomobject]@{ Pc = $pc; Old = '' }      # already this version
    }
    $was = Get-GlassDeckVersion $pc
    Write-Host "Updating GlassDeck $was in $pc" -ForegroundColor Cyan
    Write-Host '  Your PIN, layout, fan settings and sounds stay as they are.'
    Stop-GlassDeck $pc
    $copying = $false
    try {
        $root = Split-Path $pc -Parent
        $old = Join-Path $root "GlassDeck $was (before update)"
        if (Test-Path -LiteralPath $old) { $old = Join-Path $root "GlassDeck $was (before update $(Get-Date -Format 'yyyy-MM-dd HH.mm.ss'))" }
        $all = @(Get-ChildItem -LiteralPath $pc -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($pc.Length + 1) })
        $copy = Join-Path $old (Split-Path $pc -Leaf)
        Copy-GlassDeckFiles $pc $copy $all
        Copy-GlassDeckFiles $Here $old @('go-back.ps1', 'install.update.ps1')
        [IO.File]::Copy((Join-Path $Here 'go-back.cmd'), (Join-Path $old 'Go back to this version.cmd'), $true)
        $lights = Get-LightingSettings
        if ($lights) {
            $files = @(Get-ChildItem -LiteralPath $lights -Recurse -File -Force | Where-Object { $_.FullName -notmatch '\\logs\\' } | ForEach-Object { $_.FullName.Substring($lights.Length + 1) })
            Copy-GlassDeckFiles $lights (Join-Path $old 'OpenRGB settings') $files
        }
        Write-Host "  The old version is kept in $old"
        $copying = $true
        # Files the old version doesn't have come first and GlassDeck.ps1 last, so
        # the old one still starts if the PC goes off in the middle
        $new = @($new | Sort-Object { $_ -eq 'GlassDeck.ps1' }, { Test-Path -LiteralPath (Join-Path $pc $_) })
        Copy-GlassDeckFiles $Here $pc $new
    } catch {
        $why = $_.Exception.Message
        $bad = @(if ($copying) { Restore-GlassDeckFiles $copy $pc $all })
        Start-ScheduledTask -TaskName 'GlassDeck' -ErrorAction SilentlyContinue
        if ($bad) { throw "The update didn't work: $why These files could not be put back: $($bad -join ', '). Restart the PC, then double-click 'Go back to this version' in $old" }
        throw "The update didn't work, so the old version stays. $why"
    }
    [pscustomobject]@{ Pc = $pc; Old = $old }
}

# Waits until the server in $pc answers with its own version.
function Wait-GlassDeck([string]$pc) {
    $port = [int]((Get-Content -LiteralPath (Join-Path $pc 'config.json') -Raw -Encoding UTF8 | ConvertFrom-Json).port)
    $want = Get-GlassDeckVersion $pc
    for ($i = 0; $i -lt 60; $i++) {
        try { if ((Invoke-RestMethod "http://localhost:$port/hello" -TimeoutSec 3).version -eq $want) { return $true } } catch { }
        Start-Sleep -Milliseconds 500
    }
    $false
}
