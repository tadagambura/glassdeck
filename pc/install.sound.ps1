# The voice chat step of install.ps1: offers VB-CABLE, the virtual microphone
# friends hear the soundboard through. install.ps1 loads this file and calls
#
#   Install-SoundCable $here $notes
#
# GlassDeck ships nothing of VB-Audio's. After a yes it downloads their
# package from their site, checks that it is the one we know, and opens their
# own setup window. Nothing is installed without the person clicking there.
#   Terms: https://vb-audio.com/Services/licensing.htm (read 2026-12-07)

$CableUrl = 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip'
$CableSha = 'BC44E8974191A5A2427D6C979E2DAB08DBB09925F3F435DFA2F0BA3E45B6EB90'
$CableSigner = 'BUREL VINCENT'      # VB-Audio's author signs in his own name

function Test-SoundCable {
    @(Get-PnpDevice -Class MEDIA -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like 'VB-Audio Virtual Cable*' }).Count -gt 0
}

# Downloads into $dir and gives back the path of the checked setup program.
function Get-SoundCable([string]$dir) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $zip = Join-Path $dir 'vbcable.zip'
    Invoke-WebRequest -Uri $CableUrl -OutFile $zip -UseBasicParsing
    $sha = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($sha -ne $CableSha) { throw "the download isn't the version GlassDeck knows (SHA-256 $sha)" }
    $files = Join-Path $dir 'vbcable'
    Expand-Archive $zip $files
    $setup = Join-Path $files 'VBCABLE_Setup_x64.exe'
    $sig = Get-AuthenticodeSignature $setup
    if ($sig.Status -ne 'Valid') { throw "the signature of VB-Audio's setup is not valid ($($sig.Status))" }
    if ($sig.SignerCertificate.Subject -notmatch "(^|, )CN=`"?$CableSigner\b") { throw "the setup is signed by someone else: $($sig.SignerCertificate.Subject)" }
    $setup
}

# Windows may make the new cable the default speaker or mic, now or after the
# restart. This notes which ones were in use; GlassDeck puts them back
# (Repair-SoundDefaults in GlassDeck.Mix.ps1).
function Save-SoundDefaults([string]$file) {
    $names = @{}
    foreach ($flow in 0, 1) { foreach ($d in [GlassDeckAudio]::Devices($flow)) { $names[$d.Id] = $d.Name } }
    $list = @(foreach ($flow in 0, 1) { foreach ($role in 0, 1, 2) {
        $id = [GlassDeckAudio]::DefaultId($flow, $role)
        # VoiceMeeter counts: whoever uses it wants it back, not the cable
        if ($id -and -not [GlassDeckMixPick]::IsCable($names[$id])) { [ordered]@{ flow = $flow; role = $role; id = $id; name = $names[$id] } }
    } })
    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime().ToString('s')
    ConvertTo-Json -InputObject ([ordered]@{ boot = $boot; defaults = $list }) -Depth 5 | Set-Content $file -Encoding UTF8
}

# PC audio turns apps down in Windows, and a GlassDeck that was stopped from
# outside had no chance to turn them up again. For uninstall.ps1 and
# go-back.ps1: call it after GlassDeck stopped and before its files go.
# Windows only lets us reach apps that are open, so it names the others.
function Restore-AppVolumes([string]$pc) {
    $file = Join-Path $pc 'app-volumes.txt'
    if (-not (Test-Path -LiteralPath $file)) { return }
    try {
        if (-not ('GlassDeckPcLevel' -as [type])) { Add-Type -LiteralPath (Join-Path $pc 'GlassDeck.Audio.cs'), (Join-Path $pc 'GlassDeck.Mix.cs') -IgnoreWarnings }
        (New-Object GlassDeckPcLevel (New-Object GlassDeckWindowsApps), $file).Tick()
    } catch { Write-Warning "Couldn't put the apps' volumes back: $($_.Exception.Message)" }
    if (-not (Test-Path -LiteralPath $file)) { return }
    $left = @{}
    foreach ($line in [IO.File]::ReadAllLines($file)) {
        $p = $line.Split([char[]]"`t", 4)
        if ($p.Count -eq 4) { $left[$p[3].Substring($p[3].LastIndexOf('|') + 1)] = [int][math]::Round(100 * [double]::Parse($p[0], [Globalization.CultureInfo]::InvariantCulture)) }
    }
    if (-not $left.Count) { return }
    Write-Host '  These apps are closed and may be too quiet when you open them. Set them in' -ForegroundColor DarkYellow
    Write-Host '  Settings > System > Sound > Volume mixer:' -ForegroundColor DarkYellow
    foreach ($a in $left.Keys | Sort-Object) { Write-Host "    ${a}: $($left[$a])" -ForegroundColor DarkYellow }
}

function Install-SoundCable([string]$here, $notes) {
    if (-not [Environment]::Is64BitOperatingSystem -or $env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { return }
    if (Test-SoundCable) { Write-Host 'VB-CABLE is already on this PC.'; return }
    Write-Host ''
    Write-Host '  Let friends hear the soundboard (optional)' -ForegroundColor Cyan
    Write-Host '  GlassDeck can send your mic and the soundboard into Discord together.'
    Write-Host '  That needs VB-CABLE, a virtual microphone driver made by VB-Audio (www.vb-cable.com).'
    Write-Host '  VB-CABLE is donationware: it is free to use, and all participations are welcome.'
    Write-Host '  If you find it useful, you can donate at www.vb-cable.com.'
    Write-Host "  VB-Audio's own setup window opens; click Install Driver there. Windows needs a restart afterwards."
    if ((Read-Host '  Install VB-CABLE now? (y/N)').Trim() -notmatch '^y(es)?$') {
        Write-Host '  Skipped. The soundboard still plays on this PC; run install.cmd again if you change your mind.'
        return
    }
    # a folder only administrators can change, so nobody can swap the setup
    # between the check and the start
    $dir = Join-Path $env:SystemRoot "Temp\GlassDeck-$([guid]::NewGuid().ToString('N'))"
    try {
        New-Item -ItemType Directory $dir | Out-Null
        & icacls.exe $dir /inheritance:r /grant '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' | Out-Null
        if ($LASTEXITCODE) { throw "couldn't protect the download folder" }
        Write-Host '  Downloading VB-CABLE from VB-Audio...'
        $setup = Get-SoundCable $dir
        try {
            Add-Type -Path (Join-Path $here 'GlassDeck.Audio.cs'), (Join-Path $here 'GlassDeck.Mix.cs') -IgnoreWarnings
            Save-SoundDefaults (Join-Path $here 'sound-before.json')
        } catch { [void]$notes.Add('If Windows plays no sound after the restart, pick your headset again in Settings > System > Sound.') }
        Write-Host "  VB-Audio's setup is open. Click Install Driver there, and close it when it is done."
        Start-Process $setup -WorkingDirectory (Split-Path $setup) -Wait
        if (Test-SoundCable) {
            Write-Host '  VB-CABLE is installed.' -ForegroundColor Green
            [void]$notes.Add('Restart the PC to finish VB-CABLE. Then, on the tablet, open Sound, tap Friends and turn it on. In Discord, pick CABLE Output as the input device.')
        }
        else {
            Remove-Item (Join-Path $here 'sound-before.json') -ErrorAction SilentlyContinue
            [void]$notes.Add("VB-CABLE wasn't installed, so friends won't hear the soundboard. Run install.cmd again to try once more.")
        }
    } catch {
        [void]$notes.Add("VB-CABLE wasn't installed: $($_.Exception.Message). You can get it yourself at www.vb-cable.com.")
    } finally {
        Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
