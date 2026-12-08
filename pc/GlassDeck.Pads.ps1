# Soundboard pads: pause, resume, replay, hold-to-play and categories. Works
# for both players: MCI (the default output) and the voice chat mixer.
# GlassDeck.ps1 loads this file and calls it from Invoke-Sound.

$script:Holds = @{}         # file -> when the tablet last said "still holding"
$HoldLostAfter = 3          # seconds

# Soundboards saved before there were categories get the first set. A list
# Tao emptied stays empty.
function Add-PadDefaults($board) {
    if (-not $board.PSObject.Properties['categories']) {
        $board | Add-Member -NotePropertyName categories -NotePropertyValue @('Memes', 'Reactions', 'Gaming', 'Anime', 'Custom')
    }
}

function Set-PadValue($it, [string]$key, $value) {
    if ($it.PSObject.Properties[$key]) { $it.$key = $value } else { $it | Add-Member -NotePropertyName $key -NotePropertyValue $value }
}

# The parts of "update" that came later; an older tablet doesn't send them.
function Set-PadOptions($it, $b) {
    if ($null -ne $b.hold) { Set-PadValue $it 'hold' ($b.hold -eq $true) }
    if ($null -ne $b.cat) {
        $cat = [string]$b.cat
        if ($cat -and @((Get-SoundConfig).categories) -notcontains $cat) { throw 'That category is gone.' }
        Set-PadValue $it 'cat' $cat
    }
    # a sound that is playing follows its new volume at once
    [GlassDeckMix]::Gain($it.file, [float]($it.volume / 100))
    $p = $script:Playing[$it.file]
    if ($p) { try { [void][GlassDeckAudio]::Mci("setaudio $($p.alias) volume to $([int](10 * [double](Get-SoundConfig).volume * [double]$it.volume / 100))") } catch { } }
}

function Suspend-Pad([string]$file, [bool]$paused) {
    $p = $script:Playing[$file]
    if ($p) {
        [void][GlassDeckAudio]::Mci("$(if ($paused) { 'pause' } else { 'resume' }) $($p.alias)")
        $p.paused = $paused
    }
    elseif (-not [GlassDeckMix]::Pause($file, $paused)) { throw "That sound isn't playing any more." }
}

# The finger is up but the tablet couldn't say so (Wi-Fi, a flat battery).
function Stop-LostHolds {
    foreach ($f in @($script:Holds.Keys)) {
        if (((Get-Date) - $script:Holds[$f]).TotalSeconds -gt $HoldLostAfter) { Stop-Sound $f }
    }
}

function Get-CategoryName([string]$name) {
    $n = ($name -replace '[\x00-\x1f]', '').Trim()
    if (-not $n) { throw 'Give the category a name.' }
    if ($n.Length -gt 20) { $n = $n.Substring(0, 20).Trim() }
    $n
}

# name '' + to: add. name + to: rename. name + to '': remove; its sounds stay.
function Set-Category([string]$name, [string]$to) {
    $board = Get-SoundConfig
    $list = New-Object System.Collections.ArrayList (, @($board.categories))
    $at = -1
    if ($name) {
        for ($i = 0; $i -lt $list.Count; $i++) { if ($list[$i] -eq $name) { $at = $i } }
        if ($at -lt 0) { throw 'That category is gone.' }
    }
    if ($to -or -not $name) {
        $to = Get-CategoryName $to
        for ($i = 0; $i -lt $list.Count; $i++) { if ($i -ne $at -and $list[$i] -eq $to) { throw "There is already a category called $to." } }
        if ($at -ge 0) { $list[$at] = $to }
        else {
            if ($list.Count -ge 12) { throw 'Twelve categories is the most.' }
            [void]$list.Add($to)
        }
    }
    else { $list.RemoveAt($at) }
    if ($name) { foreach ($it in Get-SoundItems) { if ([string]$it.cat -eq $name) { Set-PadValue $it 'cat' $to } } }
    $board.categories = @($list)
    Save-Config
}

function Invoke-Pad($b) {
    $file = [string]$b.file
    switch ([string]$b.op) {
        # from the beginning, also when it is already playing
        'start' {
            $it = Find-SoundItem $file
            Stop-Sound $it.file
            $null = Start-Sound $it.file
            if ($b.hold -eq $true) { $script:Holds[$it.file] = Get-Date }
            return ''
        }
        'holding' { if ($script:Holds.ContainsKey($file)) { $script:Holds[$file] = Get-Date }; return '' }
        'pause' { Suspend-Pad $file $true; return '' }
        'resume' { Suspend-Pad $file $false; return '' }
        'category' { Set-Category ([string]$b.name) ([string]$b.to); return '' }
    }
    throw 'Unknown sound action.'
}
