# Updates a real GlassDeck 0.1.0 the way its owner would, and checks that nothing
# is lost. Needs admin rights, installs for real: only for CI (job pc-update).
#   dev\update-check.ps1 -OldZip 0.1.0.zip -NewZip new.zip -Work C:\somewhere
# Both ZIPs are like GitHub's: everything inside one folder, LF line ends.
param([string]$OldZip, [string]$NewZip, [string]$Work)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'This replaces the GlassDeck on this PC. It only runs in CI.' }

$u = [string][char]0xFC
$oldRoot = Join-Path $Work "T${u}r & Tao's GlassDeck (1)"      # 0.1.0 can't run in a folder with [ ]
$newRoot = Join-Path $Work 'New [2] download'
$oldPc = "$oldRoot\glassdeck-main\pc"
$newPc = "$newRoot\glassdeck-main\pc"
$config = "$oldPc\config.json"
$pin = '042917'                                                # a leading zero has to survive
$goBack = 'Go back to this version.cmd'

function Check([bool]$good, [string]$what) { if (-not $good) { throw "FAILED: $what" }; Write-Host "ok: $what" }

# ------------------------------------------------------------- helpers
function Expand-Download([string]$zip, [string]$to) {
    New-Item -ItemType Directory -Force $to | Out-Null
    [IO.Compression.ZipFile]::ExtractToDirectory($zip, $to)
    # Windows marks what came from the internet
    Get-ChildItem -LiteralPath $to -Recurse -File | ForEach-Object { Set-Content -LiteralPath $_.FullName -Stream Zone.Identifier -Value '[ZoneTransfer]', 'ZoneId=3' }
}

# A double-click, and somebody who answers. install.cmd may ask about extras: no to all of them.
function Open-Cmd([string]$file, [string[]]$answers = (@('no') * 20), [switch]$Fails) {
    Write-Host "--- $file"
    $in = "$Work\answers.txt"; $out = "$Work\out.txt"; $err = "$Work\err.txt"
    Set-Content $in $answers
    $i = New-Object Diagnostics.ProcessStartInfo 'cmd.exe', "/d /s /c `"`"$file`" < `"$in`" > `"$out`" 2> `"$err`"`""
    $i.UseShellExecute = $false
    $i.WorkingDirectory = Split-Path $file
    $p = [Diagnostics.Process]::Start($i)
    $ended = $p.WaitForExit(300000)
    Get-Content $out, $err | ForEach-Object { Write-Host "    $_" }
    if (-not $ended) { & taskkill /t /f /pid $p.Id | Out-Null; throw "FAILED: $file didn't end within 5 minutes" }
    if ([bool]$p.ExitCode -ne [bool]$Fails) { throw "FAILED: $file ended with $($p.ExitCode)" }
}

# A double-click, and somebody who closes the window at the first question about extras.
function Close-AtQuestion([string]$file) {
    Write-Host "--- $file, closed at the question"
    $out = "$Work\closed.txt"
    $i = New-Object Diagnostics.ProcessStartInfo 'cmd.exe', "/d /s /c `"`"$file`" > `"$out`" 2>&1`""
    $i.UseShellExecute = $false
    $i.RedirectStandardInput = $true               # open, but nobody types
    $p = [Diagnostics.Process]::Start($i)
    $asked = $false
    for ($n = 0; $n -lt 240 -and -not $asked -and -not $p.HasExited; $n++) {
        Start-Sleep 1
        $asked = [bool](Select-String -LiteralPath $out -Pattern '(optional)' -SimpleMatch -Quiet)
    }
    Start-Sleep 2
    $waiting = -not $p.HasExited
    if ($waiting) { & taskkill /t /f /pid $p.Id | Out-Null }
    Get-Content $out | ForEach-Object { Write-Host "    $_" }
    Check ($asked -and $waiting) 'the installer was waiting for an answer'
}

function Ask([string]$method, [string]$path, $body, [string]$with = $pin) {
    $a = @{ Method = $method; Uri = "http://127.0.0.1:8787$path"; Headers = @{ 'X-Deck-Pin' = $with }; TimeoutSec = 30 }
    if ($body) { $a.Body = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $body -Depth 10 -Compress)); $a.ContentType = 'application/json' }
    Invoke-RestMethod @a
}

function Wait-Hello {
    for ($n = 0; $n -lt 120; $n++) { try { return Ask GET '/hello' } catch { Start-Sleep -Milliseconds 500 } }
    throw "FAILED: GlassDeck doesn't answer"
}

function Get-Servers { @(Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" | Where-Object { $_.CommandLine -match '\\GlassDeck\.ps1' }) }

function Stop-GlassDeck {
    Stop-ScheduledTask -TaskName GlassDeck -ErrorAction SilentlyContinue
    Get-Servers | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep 1
}

function Read-Json([string]$file) { [IO.File]::ReadAllText($file) | ConvertFrom-Json }

# Everything in $a that $b doesn't have, as paths. Pages may be added; other lists have to be equal.
function Get-Lost($a, $b, [string]$at = 'config') {
    if ($a -is [Management.Automation.PSCustomObject]) {
        if ($b -isnot [Management.Automation.PSCustomObject]) { return $at }
        foreach ($p in $a.PSObject.Properties) {
            if (-not $b.PSObject.Properties[$p.Name]) { "$at.$($p.Name)" } else { Get-Lost $p.Value $b.($p.Name) "$at.$($p.Name)" }
        }
    } elseif ($a -is [array]) {
        if ($b -isnot [array] -or $b.Count -lt $a.Count -or ($b.Count -gt $a.Count -and $at -ne 'config.pages')) { return "$at (the list's length)" }
        for ($n = 0; $n -lt $a.Count; $n++) { Get-Lost $a[$n] $b[$n] "$at[$n]" }
    } elseif ($a -is [ValueType] -and $b -is [ValueType]) { if ([double]$a -ne [double]$b) { "$at ($a is now $b)" }
    } elseif ([string]$a -cne [string]$b) { "$at ($a is now $b)" }
}

function Get-Hashes([string]$dir) {
    $h = @{}
    foreach ($f in Get-ChildItem -LiteralPath $dir -Recurse -File -Force) { $h[$f.FullName.Substring($dir.Length + 1)] = (Get-FileHash -LiteralPath $f.FullName).Hash }
    $h
}

function Get-Backups([string]$root) { @(Get-ChildItem -LiteralPath $root -Recurse -File | Where-Object { $_.Name -eq $goBack } | ForEach-Object { $_.DirectoryName }) }

# What the tablet app does before it sends its PIN (isOurs in ui/app.js).
function Test-Proof($pair) {
    $nonce = [guid]::NewGuid().ToString('N')
    $hello = Ask GET "/hello?nonce=$nonce"
    $mac = New-Object Security.Cryptography.HMACSHA256 (, [Text.Encoding]::UTF8.GetBytes($pair.key))
    $want = -join ($mac.ComputeHash([Text.Encoding]::UTF8.GetBytes("glassdeck:$nonce")) | ForEach-Object { $_.ToString('x2') })
    $hello.id -eq $pair.id -and $hello.proof -eq $want
}

function Test-One([string]$pc, [string]$when) {
    $tasks = @(Get-ScheduledTask | Where-Object { @($_.Actions | Where-Object { $_.Arguments -match '\\GlassDeck\.ps1' }).Count })
    Check ($tasks.Count -eq 1 -and $tasks[0].TaskName -eq 'GlassDeck') "$when there is one GlassDeck task"
    Check ($tasks[0].Actions[0].Arguments.Contains("`"$pc\GlassDeck.ps1`"")) "$when it starts GlassDeck from its folder"
    $s = @(Get-Servers)
    # one that is just closing may take a moment; two that stay would both drive the fans
    for ($n = 0; $s.Count -ne 1 -and $n -le 20; $n++) {
        if ($n % 5 -eq 0) { Write-Host "    after $n s: $(@($s | ForEach-Object { "$($_.ProcessId) since $($_.CreationDate.ToString('HH:mm:ss'))" }) -join ', ')" }
        Start-Sleep 1
        $s = @(Get-Servers)
    }
    Check ($s.Count -eq 1 -and $s[0].CommandLine.Contains("$pc\GlassDeck.ps1")) "$when one server runs, from that folder"
}

function Test-Kept($before, [string]$when) {
    Start-Sleep 7       # long enough to save a wrong fan or pump mode (two readings, 2 s apart)
    $lost = @(Get-Lost $before (Read-Json $config))
    if ($lost.Count) { $lost | ForEach-Object { Write-Host "    lost: $_" } }
    Check (-not $lost.Count) "$when every setting is still there"
    $l = Ask GET '/layout'
    $points = @($l.controls.fanProfiles | Where-Object { $_.id -eq 'quiet' })[0].points | ForEach-Object { $_ } | ForEach-Object { [int]$_ }
    Check (($points -join ' ') -eq '35 25 62 44 83 100') "$when the old PIN works and the tablet gets the fan curve"
    $s = @((Ask GET '/sounds').items | Where-Object { $_.file -eq $script:sound })
    Check ($s.Count -eq 1 -and $s[0].name -eq 'Airhorn!' -and $s[0].volume -eq 35) "$when the soundboard has its sound"
    $wrong = 0
    try { $null = Ask GET '/layout' $null '999999' } catch { $wrong = [int]$_.Exception.Response.StatusCode }
    Check ($wrong -eq 401) "$when another PIN doesn't work"
}

# What the sound code notes beside config.json, as GlassDeckPcLevel and
# Save-SoundDefaults write it: an app that was turned down and is closed now, and
# the speaker from before VB-CABLE, with no restart since. GlassDeck keeps both.
function Add-SoundNotes([string]$pc) {
    $id = '{0.0.0.00000000}.{6f0c1d5e-0b7a-4c38-9a51-2f5f3c7be001}'
    [IO.File]::WriteAllLines("$pc\app-volumes.txt", [string[]]@("0.6`t0.5`t1`t$id|spotify"))
    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime().ToString('s')
    ConvertTo-Json -InputObject ([ordered]@{ boot = $boot; defaults = @([ordered]@{ flow = 0; role = 0; id = $id; name = 'Headset' }) }) -Depth 5 | Set-Content -LiteralPath "$pc\sound-before.json" -Encoding UTF8
    $script:notes = @{}
    foreach ($f in 'app-volumes.txt', 'sound-before.json') { $script:notes[$f] = [IO.File]::ReadAllText("$pc\$f") }
}
function Test-SoundNotes([string]$pc, [string]$when) {
    foreach ($f in 'app-volumes.txt', 'sound-before.json') {
        $now = if (Test-Path -LiteralPath "$pc\$f") { [IO.File]::ReadAllText("$pc\$f") } else { '(gone)' }
        if ($now -ne $script:notes[$f]) { Write-Host "    $f is now: $now" }
        Check ($now -eq $script:notes[$f]) "$when $f is unchanged"
    }
}

# ----------------------------------------------- stand-ins for the helpers
# No downloads and no hardware: LibreHardwareMonitor with two fan headers, and an OpenRGB that only answers its port.
Add-Type -AssemblyName System.IO.Compression.FileSystem
New-Item -ItemType Directory -Force $Work, "$Work\bin" | Out-Null
Add-Type -OutputAssembly "$Work\bin\LibreHardwareMonitor.exe" -OutputType ConsoleApplication -TypeDefinition @'
using System; using System.Net; using System.Text;
static class Lhm {
    // Remembers what it's told. 55 is the board's own speed, also after a restart:
    // far from the curve (36) and the pump's standard (80), so a server that
    // takes it for another program's choice loses its mode, and the test sees it.
    static readonly string[] pct = { "55", "55" };
    static string Fan(int i, string name) { string id = "/lpc/it8689e/0/";
        return ",{\"SensorId\":\"" + id + "fan/" + i + "\",\"Text\":\"" + name + "\",\"Value\":\"1000 RPM\"},{\"SensorId\":\"" + id + "control/" + i + "\",\"Text\":\"" + name + "\",\"Value\":\"" + pct[i] + ".0 %\"}"; }
    static void Main() {
        var l = new HttpListener(); l.Prefixes.Add("http://127.0.0.1:8085/"); l.Start();
        while (true) { var c = l.GetContext(); try {
            string s = "{\"result\":\"ok\"}", id = c.Request.QueryString["id"], v = c.Request.QueryString["value"];
            if (c.Request.Url.AbsolutePath == "/data.json") s = "{\"Children\":[{\"SensorId\":\"/amdcpu/0/temperature/2\",\"Text\":\"Core (Tctl/Tdie)\",\"Value\":\"50.0 C\"}" + Fan(0, "CPU Fan") + Fan(1, "System Fan #2") + "]}";
            else if (id != null) pct[id.EndsWith("1") ? 1 : 0] = v == "null" ? "55" : v;
            var b = Encoding.UTF8.GetBytes(s); c.Response.ContentType = "application/json"; c.Response.OutputStream.Write(b, 0, b.Length); c.Response.Close(); } catch (Exception) { } }
    }
}
'@
Add-Type -OutputAssembly "$Work\bin\OpenRGB.exe" -OutputType ConsoleApplication -TypeDefinition 'static class Rgb { static void Main() { var l = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, 6742); l.Start(); while (true) l.AcceptTcpClient().Close(); } }'
$orgb = Join-Path $env:ProgramFiles 'OpenRGB'
if (Test-Path $orgb) { throw 'OpenRGB is already on this machine' }
New-Item -ItemType Directory -Force $orgb, "$env:APPDATA\OpenRGB" | Out-Null
Copy-Item "$Work\bin\OpenRGB.exe" $orgb
foreach ($f in 'Configuration.json', 'Evening.orp') { Set-Content "$env:APPDATA\OpenRGB\$f" "mine: $f" }
$lights = Get-Hashes "$env:APPDATA\OpenRGB"

function Add-Tools([string]$root) {
    $d = "$root\glassdeck-main\tools\LibreHardwareMonitor"
    New-Item -ItemType Directory -Force $d | Out-Null
    Copy-Item "$Work\bin\LibreHardwareMonitor.exe" -Destination $d
    [IO.File]::WriteAllText("$d\mine.txt", 'mine')
}

# ------------------------------------------------------ 0.1.0, as used
function Install-Old([string]$root) {
    Expand-Download $OldZip $root
    Add-Tools $root
    $pc = "$root\glassdeck-main\pc"
    Open-Cmd "$pc\install.cmd"
    $h = Wait-Hello
    Check ($h.version -eq '0.1.0' -and -not $h.id) '0.1.0 runs'
    Stop-GlassDeck
    $text = [IO.File]::ReadAllText("$pc\config.json") -replace '("pin"\s*:\s*)"\d{6}"', "`$1`"$pin`""
    [IO.File]::WriteAllText("$pc\config.json", $text, (New-Object Text.UTF8Encoding $true))
    Start-ScheduledTask -TaskName GlassDeck
    $null = Wait-Hello
    # the rest as the tablet changes it
    $null = Ask POST '/control' @{ type = 'fancurve'; value = '{"id":"quiet","name":"Night","source":"cpu","points":[[35,25],[62,44],[83,100]]}' }
    $null = Ask POST '/control' @{ type = 'fan'; value = 'quiet' }
    $null = Ask POST '/control' @{ type = 'pumpheader'; value = '/lpc/it8689e/0/control/1' }
    $null = Ask POST '/control' @{ type = 'pump'; value = 'standard' }
    $null = Ask POST '/rename' @{ page = 'media'; name = "Sch${u}ler TV" }
    $null = Ask POST '/rename' @{ id = 'discord'; name = 'Friends' }
    $apps = Ask GET '/apps'
    $app = $apps | Select-Object -First 1
    if ($app.id) { $null = Ask PUT '/tile' @{ page = 'media'; index = 11; tile = @{ appId = $app.id; name = 'My own tile' } } } else { Write-Host '    (no installed apps here, so no tile of its own)' }
    $null = Invoke-RestMethod -Method Post "http://127.0.0.1:8787/sound/upload?name=horn.wav" -Headers @{ 'X-Deck-Pin' = $pin } -InFile $script:wav -ContentType 'application/octet-stream'
    $script:sound = @((Ask GET '/sounds').items)[0].file
    $null = Ask POST '/sound' @{ op = 'update'; file = $script:sound; name = 'Airhorn!'; volume = 35; color = '#FF9F0A' }
    $null = Ask POST '/sound' @{ op = 'volume'; value = 55 }
    $c = Read-Json "$pc\config.json"
    Check ($c.pin -ceq $pin -and $c.controls.cooling.fanMode -eq 'quiet' -and $c.controls.cooling.pumpMode -eq 'standard' -and @($c.controls.cooling.pumpIds)[0] -eq '/lpc/it8689e/0/control/1' `
        -and $c.soundboard.volume -eq 55 -and @($c.pages | Where-Object { $_.title -eq "Sch${u}ler TV" }).Count -eq 1) '0.1.0 saved the PIN, fans, pump, layout and sounds'
}
$script:wav = @(Get-ChildItem (Join-Path $PSScriptRoot 'sounds') -Filter *.wav)[0].FullName

Write-Host "`n=== 0.1.0, installed and used"
Install-Old $oldRoot
$oldHello = Ask GET '/hello'
$before = Read-Json $config
$files = Get-Hashes $oldPc
$tools = Get-Hashes "$oldRoot\glassdeck-main\tools"
Test-One $oldPc 'before the update'
Test-Kept $before 'before the update'

Write-Host "`n=== the update"
Expand-Download $NewZip $newRoot
$newVersion = [regex]::Match([IO.File]::ReadAllText("$newPc\GlassDeck.ps1"), "\`$Version\s*=\s*'([^']+)'").Groups[1].Value
$rgb = @(Get-Process OpenRGB)
Open-Cmd "$newPc\install.cmd"
$h = Wait-Hello
Check ($h.version -eq $newVersion -and $newVersion -ne '0.1.0') "$newVersion runs"
Test-One $oldPc 'after the update'
Test-Kept $before 'after the update'
Check ($h.mac -and $h.mac -eq $oldHello.mac) 'a tablet paired with 0.1.0 recognises its PC'
$pair = Ask GET '/pair'
Check ([bool]$pair.key -and (Test-Proof $pair)) 'and gets a key that the PC can prove'

$backups = @(Get-Backups $oldRoot)
Check ($backups.Count -eq 1) 'there is one backup, with a way back'
$backup = $backups[0]
Check ((Split-Path $backup -Leaf) -eq 'GlassDeck 0.1.0 (before update)') "it's called $(Split-Path $backup -Leaf)"
$kept = Get-Hashes "$backup\pc"
$differ = @($files.Keys | Where-Object { $kept[$_] -ne $files[$_] })
if ($differ.Count) { Write-Host "    differ: $($differ -join ', ')" }
Check (-not $differ.Count) "all $($files.Count) old files are in it, unchanged"
$kept = Get-Hashes "$backup\OpenRGB settings"
Check (-not @($lights.Keys | Where-Object { $kept[$_] -ne $lights[$_] }).Count) "and OpenRGB's settings"
$still = @(Get-Process OpenRGB)
Check ($rgb.Count -eq 1 -and $still.Count -eq 1 -and $still[0].Id -eq $rgb[0].Id) 'OpenRGB kept running, so the lights kept their colours'

function Test-Outside([string]$when) {
    $now = Get-Hashes "$oldRoot\glassdeck-main\tools"
    $bad = @($tools.Keys | Where-Object { $now[$_] -ne $tools[$_] })
    $now = Get-Hashes "$env:APPDATA\OpenRGB"
    $bad += @($lights.Keys | Where-Object { $now[$_] -ne $lights[$_] })
    if ($bad.Count) { Write-Host "    differ: $($bad -join ', ')" }
    Check (-not $bad.Count) "$when the sensor program and OpenRGB's settings are unchanged"
}
Test-Outside 'after the update'
$infs = @(Get-ChildItem "$env:windir\INF\oem*.inf" | Where-Object { [IO.File]::ReadAllText($_.FullName) -match 'MttVDD' })
Check (-not $infs.Count -and -not (Get-ScheduledTask -TaskName 'GlassDeck Display' -ErrorAction SilentlyContinue) -and -not (Test-Path "$env:ProgramFiles\GlassDeck Display")) 'answering no to Extra Display installs none of it'
Check (-not @(Get-PnpDevice -Class MEDIA -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like 'VB-Audio Virtual Cable*' }).Count) 'and no VB-CABLE'
$null = Ask POST '/sound' @{ op = 'volume'; value = 61 }
Check ((Read-Json $config).soundboard.volume -eq 61) 'the new version can save its settings'
$null = Ask POST '/sound' @{ op = 'volume'; value = 55 }

Write-Host "`n=== install.cmd from the ZIP a second time"
$after = Read-Json $config
Open-Cmd "$newPc\install.cmd"
$null = Wait-Hello
Test-One $oldPc 'after the second run'
Test-Kept $after 'after the second run'
Check (@(Get-Backups $oldRoot).Count -eq 1) 'it made no second backup'
$kept = Get-Hashes "$backup\pc"
Check (-not @($files.Keys | Where-Object { $kept[$_] -ne $files[$_] }).Count) 'and left the first one alone'
Check (Test-Proof $pair) 'the tablet still recognises the PC'

Write-Host "`n=== going back"
Add-SoundNotes $oldPc
Stop-GlassDeck
Start-ScheduledTask -TaskName GlassDeck     # it reads them when it starts
$null = Wait-Hello
Start-Sleep 7
Test-SoundNotes $oldPc 'with the new version running'
Open-Cmd "$backup\$goBack" 'no', ''
Check ((Ask GET '/hello').version -eq $newVersion -and -not @(Get-Lost $after (Read-Json $config)).Count) 'answering no changes nothing'
Open-Cmd "$backup\$goBack" 'yes', ''
Check ([IO.File]::ReadAllText("$Work\out.txt") -match "PIN $pin and tap Connect") 'it says how to connect the tablet again'
Check ([IO.File]::ReadAllText("$Work\out.txt") -match 'spotify: 60') 'and which closed app may be too quiet'
$h = Wait-Hello
Check ($h.version -eq '0.1.0') '0.1.0 runs again'
Test-One $oldPc 'after going back'
Test-Kept $before 'after going back'
Test-SoundNotes $oldPc 'after going back'
$now = Read-Json $config
foreach ($k in 'pcId', 'pairKey') { $now.PSObject.Properties.Remove($k) }   # kept for the next update; 0.1.0 ignores them
$more = @(Get-Lost $now $before)
if ($more.Count) { Write-Host "    new: $($more -join ', ')" }
Check (-not $more.Count) 'and nothing else is in the settings'
Check (Test-Path -LiteralPath "$oldPc\config.newer.json") 'the newer settings are kept beside them'
Test-Outside 'after going back'

Write-Host "`n=== updating again, then deleting the download"
Open-Cmd "$newPc\install.cmd"
$h = Wait-Hello
Check ($h.version -eq $newVersion) "$newVersion runs again"
Test-One $oldPc 'after updating again'
Test-Kept $before 'after updating again'
Test-SoundNotes $oldPc 'after updating again'
Check (Test-Proof $pair) 'a tablet paired before going back still recognises the PC'
Remove-Item -LiteralPath $newRoot -Recurse -Force
Stop-GlassDeck
Start-ScheduledTask -TaskName GlassDeck
$h = Wait-Hello
Check ($h.version -eq $newVersion) 'it starts without the download'
Test-Kept $before 'without the download'
Open-Cmd "$oldPc\install.cmd"
$null = Wait-Hello
Test-One $oldPc 'after running install.cmd where GlassDeck lives'
Test-Kept $before 'after running install.cmd where GlassDeck lives'
Test-SoundNotes $oldPc 'after running install.cmd where GlassDeck lives'

# Another PC, as far as GlassDeck can tell.
function Clear-GlassDeck {
    Stop-GlassDeck
    Unregister-ScheduledTask -TaskName GlassDeck -Confirm:$false
    Get-Process LibreHardwareMonitor -ErrorAction SilentlyContinue | Stop-Process -Force
    Remove-Item -LiteralPath (Join-Path ([Environment]::GetFolderPath('MyMusic')) 'GlassDeck Sounds') -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host "`n=== an update that fails halfway"
Clear-GlassDeck
$halfRoot = Join-Path $Work 'Half'
$halfPc = "$halfRoot\glassdeck-main\pc"
Install-Old $halfRoot
$config = "$halfPc\config.json"
$before = Read-Json $config
$files = Get-Hashes $halfPc
Expand-Download $NewZip $newRoot
$held = [IO.File]::Open("$halfPc\GlassDeck.Audio.cs", 'Open', 'Read', 'Read')     # can be read, not replaced
try {
    Open-Cmd "$newPc\install.cmd" -Fails
    Check ([IO.File]::ReadAllText("$Work\out.txt") -match 'so the old version stays') 'it says that the old version stays'
    $now = Get-Hashes $halfPc
    $differ = @($files.Keys | Where-Object { $now[$_] -ne $files[$_] })
    if ($differ.Count) { Write-Host "    differ: $($differ -join ', ')" }
    Check (-not $differ.Count) 'every old file is as it was'
    Check ((Wait-Hello).version -eq '0.1.0') '0.1.0 runs again by itself'
    Test-One $halfPc 'after the failed update'
    Test-Kept $before 'after the failed update'
} finally { $held.Close() }

Write-Host "`n=== the window closed in the middle, then a second try"
Close-AtQuestion "$newPc\install.cmd"
Check ((Wait-Hello).version -eq $newVersion) "$newVersion runs although the installer never finished"
Test-One $halfPc 'with the window closed'
Test-Kept $before 'with the window closed'
Open-Cmd "$newPc\install.cmd"
Check ((Wait-Hello).version -eq $newVersion) 'the second try works'
Test-One $halfPc 'after the second try'
Test-Kept $before 'after the second try'

Write-Host "`n=== the new ZIP extracted over the old folder"
Clear-GlassDeck
$overRoot = Join-Path $Work 'Over'
Install-Old $overRoot
$config = "$overRoot\glassdeck-main\pc\config.json"
$before = Read-Json $config
$z = [IO.Compression.ZipFile]::OpenRead($NewZip)
foreach ($e in $z.Entries | Where-Object { $_.Name }) {
    $to = Join-Path $overRoot $e.FullName
    New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
    [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $to, $true)
}
$z.Dispose()
Open-Cmd "$overRoot\glassdeck-main\pc\install.cmd"
$h = Wait-Hello
Check ($h.version -eq $newVersion) "$newVersion runs"
Test-One "$overRoot\glassdeck-main\pc" 'extracted over it,'
Test-Kept $before 'extracted over it,'
Check (@(Get-Backups $overRoot).Count -eq 0) "it doesn't offer a way back that it can't keep"
Check (-not @(Get-Lost $before (Read-Json "$overRoot\glassdeck-main\pc\config.before-update.json")).Count) 'but keeps the settings from before'

Stop-GlassDeck
Write-Host "`nThe update loses nothing, and there is a way back"
