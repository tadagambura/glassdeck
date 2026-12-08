# Voice chat sound: the settings and endpoints of the mixer in GlassDeck.Mix.cs.
# GlassDeck.ps1 loads this file; it uses its Config, Save-Config and the
# soundboard functions. Off until it is turned on from the tablet, because it
# keeps the microphone open. While it is off, or there is no virtual
# microphone, the soundboard plays through MCI on the default output.

function Get-MixConfig {
    $c = $script:Config
    if (-not $c.PSObject.Properties['mix']) { $c | Add-Member -NotePropertyName mix -NotePropertyValue ([pscustomobject]@{}) }
    $defaults = [ordered]@{
        on = $false; mic = 100; friends = 80; pc = 100
        micId = ''; micName = ''; headsetId = ''; headsetName = ''; cableId = ''; cableName = ''
    }
    foreach ($k in $defaults.Keys) {
        if (-not $c.mix.PSObject.Properties[$k]) { $c.mix | Add-Member -NotePropertyName $k -NotePropertyValue $defaults[$k] }
    }
    $c.mix
}

# Hands the saved settings to the mixer. The soundboard's own volume is what
# the headset hears, as it was before friends had a level of their own.
function Update-Mix {
    $m = Get-MixConfig
    [GlassDeckMix]::Levels([float]($m.mic / 100), [float]($m.friends / 100), [float]((Get-SoundConfig).volume / 100))
    if ($script:PcLevel) { $script:PcLevel.Set([float]$(if ($m.on) { $m.pc / 100 } else { 1 })) }
    [GlassDeckMix]::Configure([bool]$m.on, [string]$m.cableId, [string]$m.cableName, [string]$m.micId, [string]$m.micName, [string]$m.headsetId, [string]$m.headsetName)
}

# PC audio keeps the apps' own levels in a file next to config.json. If
# GlassDeck was killed while apps were turned down, starting it repairs them.
$script:PcLevel = $null
function Start-Mix {
    $script:PcLevel = New-Object GlassDeckPcLevel (New-Object GlassDeckWindowsApps), (Join-Path (Split-Path $ConfigPath) 'app-volumes.txt')
    Update-Mix
    $script:PcLevel.Start()
}

# After install.sound.ps1 added the cable: if Windows made it the default
# speaker or mic, go back to the one that was in use. Watches until two
# minutes after the first start that follows a restart of the PC, because that
# is when the cable first appears.
$SoundBefore = Join-Path $PSScriptRoot 'sound-before.json'
$script:SoundLook = [datetime]::MinValue
$script:SoundSince = Get-Date
function Repair-SoundDefaults {
    if ((Get-Date) -lt $script:SoundLook) { return }
    $script:SoundLook = (Get-Date).AddSeconds(5)
    if (-not (Test-Path $SoundBefore)) { return }
    $was = Get-Content $SoundBefore -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($d in @($was.defaults)) {
        $list = [GlassDeckAudioDevice[]]@([GlassDeckAudio]::Devices([int]$d.flow))
        $id = [GlassDeckMixPick]::Undo($list, [GlassDeckAudio]::DefaultId([int]$d.flow, [int]$d.role), [string]$d.id, [string]$d.name)
        if ($id) { [GlassDeckAudio]::SetDefault($id, [int]$d.role) }
    }
    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime()
    $then = [datetime]::Parse([string]$was.boot, [Globalization.CultureInfo]::InvariantCulture, 'AssumeUniversal, AdjustToUniversal')
    # the clock can be set right at start-up, which moves the boot time a little
    if (($boot - $then).TotalSeconds -gt 60 -and ((Get-Date) - $script:SoundSince).TotalMinutes -gt 2) { Remove-Item $SoundBefore }
}

function Stop-Mix {
    if ($script:PcLevel) { $script:PcLevel.Stop() }
    [GlassDeckMix]::Shutdown()
}

# The mixer's app sliders show and set an app's own level, not the one PC
# audio turned it down to.
function Get-AppLevel([string]$key, [float]$inWindows) {
    if (-not $script:PcLevel) { return $inWindows }
    $script:PcLevel.Own([GlassDeckWindowsApps]::Key([GlassDeckAudio]::DefaultId(0), $key), $inWindows)
}
function Set-AppLevel([string]$key, [float]$level) {
    if (-not $script:PcLevel) { return [GlassDeckAudio]::SetAppVolume($key, $level) }
    try { $script:PcLevel.SetOwn([GlassDeckWindowsApps]::Key([GlassDeckAudio]::DefaultId(0), $key), $level); 1 } catch { 0 }
}

function Test-MixPlaying([string]$file) { @([GlassDeckMix]::Playing() | Where-Object { $_.Key -eq $file }).Count -gt 0 }

function Start-MixSound($it) {
    try { [GlassDeckMix]::Play($it.file, (Join-Path (Get-SoundFolder) $it.file), [float]([double]$it.volume / 100)) }
    catch {
        $why = if ($_.Exception.InnerException) { $_.Exception.InnerException.Message } else { $_.Exception.Message }
        throw "Couldn't play $($it.name): $why"
    }
}

function Get-MixPlaying {
    [GlassDeckMix]::Playing() | ForEach-Object { [ordered]@{ file = $_.Key; pos = $_.Position; len = $_.Length; paused = $_.Paused } }
}

function Get-Mix {
    $m = Get-MixConfig
    $outs = @([GlassDeckAudio]::Devices(0)); $ins = @([GlassDeckAudio]::Devices(1))
    $s = [GlassDeckMix]::Status()
    # chosen = '' means "the one Windows uses"; a chosen device that is
    # unplugged keeps its name, so the tablet can say what it waits for
    $side = {
        param($list, [bool]$virtual, [string]$id, [string]$name, [string]$nowId, [string]$nowName, [string]$state)
        [ordered]@{
            chosen = $id; chosenName = $name; id = $nowId; name = $nowName; state = $state
            devices = @($list | Where-Object { [GlassDeckMixPick]::IsVirtual($_.Name) -eq $virtual } | ForEach-Object { [ordered]@{ id = $_.Id; name = $_.Name } })
        }
    }
    $c = [GlassDeckMix]::LastCheck
    $check = if ($c) {
        [ordered]@{
            done = $c.Done
            lines = @(foreach ($k in 'Mic', 'Cable', 'Head') { $l = $c.$k; [ordered]@{ key = $k.ToLower(); state = $l.State; text = $l.Text } })
        }
    } else { $null }
    $cable = [GlassDeckMixPick]::Cable([GlassDeckAudioDevice[]]$outs, [string]$m.cableId, [string]$m.cableName)
    [ordered]@{
        ok        = $true
        installed = $null -ne $cable
        on        = $s.On
        ready     = $s.Ready
        levels    = [ordered]@{ mic = [int]$m.mic; friends = [int]$m.friends; headset = [int](Get-SoundConfig).volume; pc = [int]$m.pc }
        peaks     = [ordered]@{ mic = [int](100 * $s.MicPeak); friends = [int](100 * $s.FriendsPeak) }
        gaps      = [ordered]@{ mic = $s.MicGaps; headset = $s.HeadGaps }
        check     = $check
        cable     = & $side $outs $true $m.cableId $m.cableName $s.CableId $s.CableName $s.CableState
        mic       = & $side $ins $false $m.micId $m.micName $s.MicId $s.MicName $s.MicState
        headset   = & $side $outs $false $m.headsetId $m.headsetName $s.HeadId $s.HeadName $s.HeadState
    }
}

function Invoke-Mix($b) {
    $m = Get-MixConfig
    $key = [string]$b.key
    switch ([string]$b.op) {
        'on' {
            $on = $b.value -eq $true
            if ($on -and -not (Get-Mix).installed) { throw 'There is no virtual microphone on this PC yet. Run install.cmd on the PC to add VB-CABLE.' }
            # a sound that is playing stops: it can't move between the two players
            Stop-AllSounds
            $m.on = $on
            Save-Config; Update-Mix
            return $(if ($on) { 'Friends can hear the soundboard' } else { 'Voice chat sound is off' })
        }
        'level' {
            $v = [int][math]::Max(0, [math]::Min(100, [double]$b.value))
            switch ($key) {
                'mic' { $m.mic = $v }
                'friends' { $m.friends = $v }
                'headset' { (Get-SoundConfig).volume = $v }
                'pc' { $m.pc = $v }
                default { throw 'Unknown level.' }
            }
            Save-Config; Update-Mix
            return ''
        }
        'check' {
            if (-not $m.on) { throw 'Turn it on first.' }
            [GlassDeckMix]::StartCheck()
            return ''
        }
        'device' {
            if ($key -notin 'mic', 'headset', 'cable') { throw 'Unknown device.' }
            $id = [string]$b.id; $name = ''
            if ($id) {
                $d = @([GlassDeckAudio]::Devices($(if ($key -eq 'mic') { 1 } else { 0 }))) | Where-Object { $_.Id -eq $id } | Select-Object -First 1
                if (-not $d) { throw "That device isn't connected." }
                # the cable as its own microphone would howl; a real speaker as
                # the cable would play the microphone out loud
                if ([GlassDeckMixPick]::IsVirtual($d.Name) -ne ($key -eq 'cable')) { throw "$($d.Name) can't be used for that." }
                $name = $d.Name
            }
            $m."$($key)Id" = $id; $m."$($key)Name" = $name
            Save-Config; Update-Mix
            return $(if ($name) { $name } else { 'Follows Windows' })
        }
    }
    throw 'Unknown voice chat action.'
}
