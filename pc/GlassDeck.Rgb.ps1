# Lighting, the part the server and lights-report.ps1 share. GlassDeck.Rgb.cs
# talks to OpenRGB; this turns what it found into a report.
# Dot-sourced. Plain ASCII: PowerShell 5.1 reads this file as ANSI.

$script:RgbPort = 6742
# USB chips GIGABYTE boards drive their headers with, and the ones OpenRGB 1.1 knows
$script:BoardChipVendors = @(0x048D, 0x0414)
$script:BoardChipsKnown = @('048D:8297', '048D:8950', '048D:5702', '048D:5711', '0414:A100')

function Get-OpenRgbExe {
    $exe = $null
    if ($script:Config) { $exe = [string]$script:Config.controls.rgb.exe }
    if (-not $exe) { $exe = Join-Path $env:ProgramFiles 'OpenRGB\OpenRGB.exe' }
    $exe
}

function Get-RgbModeName($modes, [int]$index) {
    if ($index -ge 0 -and $index -lt $modes.Count) { $modes[$index].Name } else { $null }
}

# What the scan means, worst first. It says what was seen, and only calls
# something the cause when OpenRGB itself can't light a header because of it.
function Get-LightsFindings($scan, [bool]$installed, [bool]$controlCenter) {
    $out = New-Object System.Collections.ArrayList
    function Add-Finding([string]$level, [string]$code, [string]$text) { [void]$out.Add([ordered]@{ level = $level; code = $code; text = $text }) }

    if ([string]$scan.Fault -ne 'None') {
        if ([string]$scan.Fault -eq 'Refused') {
            if ($scan.OpenRgbRunning) { Add-Finding 'problem' 'openrgb-no-server' "OpenRGB is running, but its SDK server isn't answering on port $($scan.Port). Close OpenRGB and run install.cmd again: it starts OpenRGB with the server on." }
            elseif ($installed) { Add-Finding 'problem' 'openrgb-stopped' "OpenRGB is installed but isn't running, so nothing can change the lights." }
            else { Add-Finding 'problem' 'openrgb-missing' "OpenRGB isn't installed. Run install.cmd." }
        } else { Add-Finding 'problem' 'openrgb-fault' $scan.Error }
    } else {
        if ($scan.Detecting) { Add-Finding 'info' 'detecting' 'OpenRGB is still looking for devices. Run this again in a minute.' }
        $boards = @($scan.Devices | Where-Object { $_.TypeName -eq 'motherboard' })
        if (-not $scan.Devices.Count) { Add-Finding 'problem' 'no-devices' 'OpenRGB is running but has found nothing it can light.' }
        if (-not $boards.Count) {
            $chips = @(Get-BoardChips $scan | Where-Object { $_.lighting })
            if ($null -eq $scan.Chips) { Add-Finding 'problem' 'board-missing' "OpenRGB hasn't found the motherboard, so it can't reach its fan and strip headers. This version can't say whether the board's lighting chip is there." }
            elseif (-not $chips.Count) { Add-Finding 'problem' 'board-chip-missing' "OpenRGB hasn't found the motherboard, and no GIGABYTE lighting chip shows up on USB. Nothing can reach the fan and strip headers until it does." }
            elseif (@($chips | Where-Object { $_.known }).Count) { Add-Finding 'problem' 'board-chip-unused' "The board's lighting chip ($($chips[0].id)) is there, but OpenRGB didn't take it. Its detector may be switched off in OpenRGB, or another program may be holding the chip." }
            else { Add-Finding 'problem' 'board-chip-unknown' "The board's lighting chip ($($chips[0].id)) is there, but it isn't one OpenRGB 1.1 is known to support." }
        }
        foreach ($b in $boards) {
            $headers = @($b.Zones | Where-Object { $_.Resizable })
            $empty = @($headers | Where-Object { $_.Leds -eq 0 })
            $set = @($headers | Where-Object { $_.Leds -gt 0 })
            $names = ($empty | ForEach-Object { $_.Name }) -join ', '
            if ($empty.Count -and -not $set.Count) { Add-Finding 'problem' 'headers-zero' "Every addressable header on the board is set to 0 LEDs ($names). OpenRGB sends nothing to a header with 0 LEDs, so fans or a cooler plugged in there can't change." }
            elseif ($empty.Count) { Add-Finding 'warning' 'header-zero' "Set to 0 LEDs: $names. That's right for an empty header, but anything plugged in there can't change." }
            if ($set.Count) { Add-Finding 'info' 'headers-set' "Headers with LEDs set: $(($set | ForEach-Object { "$($_.Name) ($($_.Leds))" }) -join ', '). If something there still doesn't change, OpenRGB is sending to it, so look at the LED count, the cable, a fan hub with its own controller, or another lighting program." }
        }
    }
    if ($scan.OtherPrograms.Count) { Add-Finding 'warning' 'other-programs' "Running now and able to change the same lights: $($scan.OtherPrograms -join ', ')." }
    elseif ($controlCenter) { Add-Finding 'info' 'control-center' "GIGABYTE Control Center is installed. None of its programs were recognised as running." }
    $rank = @{ problem = 0; warning = 1; info = 2 }
    # a plain loop: Sort-Object in 5.1 doesn't keep the order of equals
    foreach ($level in 0..2) { foreach ($f in $out) { if ($rank[$f.level] -eq $level) { $f } } }
}

# The GIGABYTE lighting chips among the USB devices. Only the FF89/CC interface
# takes lighting commands; other interfaces of the same chip don't count.
function Get-BoardChips($scan) {
    foreach ($c in $scan.Chips) {
        if ($c -and $script:BoardChipVendors -contains $c.VendorId) {
            $id = '{0:X4}:{1:X4}' -f $c.VendorId, $c.ProductId
            [ordered]@{ id = $id; product = $c.Product; lighting = ($c.UsagePage -eq 0xFF89 -and $c.Usage -eq 0xCC); known = ($script:BoardChipsKnown -contains $id) }
        }
    }
}

function ConvertTo-LightsReport($scan) {
    $installed = Test-Path (Get-OpenRgbExe)
    $controlCenter = [bool]@(@($env:ProgramFiles, ${env:ProgramFiles(x86)}) | Where-Object { $_ -and (Test-Path (Join-Path $_ 'GIGABYTE\Control Center')) }).Count
    [ordered]@{
        at       = $scan.At.ToString('yyyy-MM-ddTHH:mm:ssZ')
        openrgb  = [ordered]@{
            ok = ([string]$scan.Fault -eq 'None'); error = $scan.Error; installed = $installed; running = $scan.OpenRgbRunning
            name = $scan.ServerName; protocol = $scan.Protocol; detecting = $scan.Detecting
        }
        findings = @(Get-LightsFindings $scan $installed $controlCenter)
        devices  = @($scan.Devices | ForEach-Object {
            $d = $_
            [ordered]@{
                id = $d.Id; type = $d.TypeName; name = $d.Name; label = $d.DisplayName; vendor = $d.Vendor; description = $d.Description
                version = $d.Version; leds = $d.Leds; mode = (Get-RgbModeName $d.Modes $d.ActiveMode); modes = @($d.Modes | ForEach-Object { $_.Name })
                zones = @($d.Zones | ForEach-Object {
                    [ordered]@{
                        index = $_.Index; name = $_.Name; label = $_.DisplayName; leds = $_.Leds; min = $_.LedsMin; max = $_.LedsMax
                        resizable = $_.Resizable; mode = (Get-RgbModeName $_.Modes $_.ActiveMode); modes = @($_.Modes | ForEach-Object { $_.Name })
                    }
                })
            }
        })
        chipsRead = ($null -ne $scan.Chips)
        chips    = @(Get-BoardChips $scan)
        others   = @($scan.OtherPrograms)
        controlCenter = $controlCenter
    }
}

# GET /lights/report. Answers at once with the last scan; asks for a new one
# when that is older than 5 s. Ask again while scanning is true.
function Get-LightsReport {
    $last = [GlassDeckRgb]::Last
    if (-not $last -or ([datetime]::UtcNow - $last.At).TotalSeconds -gt 5) { [GlassDeckRgb]::StartScan($script:RgbPort) }
    $scanning = [GlassDeckRgb]::Scanning
    $last = [GlassDeckRgb]::Last
    [ordered]@{ scanning = $scanning; report = $(if ($last) { ConvertTo-LightsReport $last } else { $null }) }
}

# The same report as text, for a person to read or send on.
function Format-LightsReport($r) {
    "GlassDeck lighting report, $($r.at)"
    'This only looked. No light was changed.'
    ''
    'WHAT IT FOUND'
    if (-not @($r.findings).Count) { '  Nothing to report.' }
    foreach ($f in $r.findings) { "  [$($f.level)] $($f.text)" }
    ''
    'OPENRGB'
    "  installed: $($r.openrgb.installed)   running: $($r.openrgb.running)   answering: $($r.openrgb.ok)"
    if ($r.openrgb.name) { "  $($r.openrgb.name), protocol $($r.openrgb.protocol)" }
    if ($r.openrgb.error) { "  $($r.openrgb.error)" }
    ''
    "DEVICES ($(@($r.devices).Count))"
    foreach ($d in $r.devices) {
        "  $($d.name) [$($d.type)], $($d.leds) LEDs, mode: $($d.mode)"
        if ($d.description -or $d.version) { "    $($d.description) $($d.version)" }
        "    modes: $($d.modes -join ', ')"
        foreach ($z in $d.zones) {
            $size = if ($z.resizable) { "$($z.leds) LEDs (can be set from $($z.min) to $($z.max))" } else { "$($z.leds) LEDs" }
            $label = if ($z.label) { " '$($z.label)'" } else { '' }
            $own = if ($z.mode) { ", own mode: $($z.mode)" } else { '' }
            "    - $($z.name)${label}: $size$own"
        }
    }
    ''
    'BOARD LIGHTING CHIPS ON USB'
    if (-not $r.chipsRead) { "  Couldn't be read." }
    elseif (-not @($r.chips).Count) { '  None.' }
    foreach ($c in $r.chips) { "  $($c.id) $($c.product)$(if ($c.lighting) { ' (takes lighting commands)' })" }
    ''
    'OTHER LIGHTING PROGRAMS'
    "  running: $(if (@($r.others).Count) { $r.others -join ', ' } else { 'none recognised' })"
    "  GIGABYTE Control Center installed: $($r.controlCenter)"
}

# ------------------------------------------------- headers: names and LED counts
# config.json, controls.lights.headers: one entry per header someone set up here.
#   leds     what GlassDeck last set, used again if OpenRGB comes back with 0
#   checked  the count was set on the tablet, not just found in OpenRGB
#   empty    nothing is plugged in, so 0 is right
#   before   the size to go back to; only there while a header is being counted
function Get-LightsConfig {
    $c = $script:Config.controls
    if (-not $c.PSObject.Properties['lights']) { $c | Add-Member -NotePropertyName lights -NotePropertyValue ([pscustomobject]@{}) }
    if (-not $c.lights.PSObject.Properties['headers']) { $c.lights | Add-Member -NotePropertyName headers -NotePropertyValue @() }
    $c.lights
}

# The saved entry for a header, or $null. Reads only: it never adds to config.json.
function Find-SavedHeader([string]$device, [string]$zone) {
    $c = $script:Config.controls
    if (-not $c.PSObject.Properties['lights']) { return $null }
    @($c.lights.headers) | Where-Object { $_ -and $_.device -eq $device -and $_.zone -eq $zone } | Select-Object -First 1
}

function Set-SavedHeader([string]$device, [string]$zone, [hashtable]$values) {
    $h = Find-SavedHeader $device $zone
    if (-not $h) {
        $k = Get-LightsConfig
        $h = [pscustomobject]@{ device = $device; zone = $zone; name = ''; leds = 0; checked = $false; empty = $false }
        $k.headers = @(@($k.headers) | Where-Object { $_ }) + $h
    }
    foreach ($v in $values.Keys) { $h | Add-Member -Force -NotePropertyName $v -NotePropertyValue $values[$v] }
    $h
}

# Every header whose LED count can be set, from the last scan.
function Get-LightHeaders {
    $scan = [GlassDeckRgb]::Last
    if (-not $scan) { return }
    foreach ($d in $scan.Devices) {
        foreach ($z in $d.Zones) {
            if (-not $z.Resizable) { continue }
            $h = Find-SavedHeader $d.Name $z.Name
            $before = if ($h -and $h.PSObject.Properties['before']) { [int]$h.before } else { $z.Leds }
            [ordered]@{
                device = $d.Name; type = $d.TypeName; zone = $z.Name; name = $(if ($h) { [string]$h.name } else { '' })
                leds = $before; max = $z.LedsMax; checked = [bool]($h -and $h.checked); empty = [bool]($h -and $h.empty -and $before -eq 0)
            }
        }
    }
}

function Find-SavedLook([string]$device, [string]$zone) {
    $c = $script:Config.controls
    if (-not $c.PSObject.Properties['lights'] -or -not $c.lights.PSObject.Properties['looks']) { return $null }
    @($c.lights.looks) | Where-Object { $_ -and $_.device -eq $device -and $_.zone -eq $zone } | Select-Object -First 1
}

# Every part that can have a look of its own, from the last scan. Devices with
# the same name, such as two sticks of RAM, are one part.
function Get-LightParts {
    $scan = [GlassDeckRgb]::Last
    if (-not $scan) { return }
    $seen = @{}
    foreach ($d in $scan.Devices) {
        if ($seen[$d.Name]) { continue }
        $seen[$d.Name] = $true
        foreach ($key in [RgbEffects]::Parts($d)) {
            $effects = @([RgbEffects]::Available($d, $key))
            if (-not $effects.Count) { continue }
            $leds = [RgbEffects]::Leds($d, $key)
            $name = if ($d.DisplayName) { $d.DisplayName } else { $d.Name }
            $unchecked = $false
            if ($key -eq '*') { $name = 'Board' }
            foreach ($z in [RgbEffects]::Zones($d, $key)) {
                if (-not $z.Resizable) { continue }
                $h = Find-SavedHeader $d.Name $z.Name
                if ($h -and $h.PSObject.Properties['before']) { $leds += [int]$h.before - $z.Leds }
                $has = if ($h -and $h.PSObject.Properties['before']) { [int]$h.before } else { $z.Leds }
                if ($has -gt 0 -and -not ($h -and $h.checked)) { $unchecked = $true }
                if ($key) { $name = if ($h -and $h.name) { [string]$h.name } else { $z.Name } }
            }
            if ($key -and $leds -eq 0) { continue }       # nothing to light up until its count is set
            $s = Find-SavedLook $d.Name $key
            # effects that move along the LEDs need the right count
            $count = @(foreach ($e in 'rainbow', 'wave') { if ($unchecked -and $effects -contains $e -and [RgbEffects]::IsSoftware($d, $key, $e, 100)) { $e } })
            [ordered]@{
                device = $d.Name; zone = $key; type = $d.TypeName; name = $name; leds = $leds; effects = $effects; count = $count
                look = $(if ($s) { [ordered]@{ effect = [string]$s.effect; color = [string]$s.color; brightness = [int]$s.brightness; speed = [int]$s.speed } })
            }
        }
    }
}

function ConvertTo-LightColor([string]$hex) {
    $n = [Convert]::ToUInt32($hex, 16)
    [uint32]((($n -band 0xFF) * 65536) + ($n -band 0xFF00) + [math]::Floor($n / 65536))
}

# Hands the saved looks to the worker, which sends only what changed.
function Send-Looks {
    $c = $script:Config.controls
    $list = New-Object 'System.Collections.Generic.List[RgbLook]'
    if ($c.PSObject.Properties['lights'] -and $c.lights.PSObject.Properties['looks']) {
        foreach ($s in @($c.lights.looks)) {
            # config.json can be edited by hand: one bad entry doesn't stop the rest
            if (-not $s -or [RgbEffects]::All -notcontains [string]$s.effect -or [string]$s.color -notmatch '^[0-9A-Fa-f]{6}$') { continue }
            $l = New-Object RgbLook
            $l.Device = [string]$s.device; $l.Zone = [string]$s.zone; $l.Effect = [string]$s.effect; $l.Color = ConvertTo-LightColor $s.color
            $l.Brightness = [math]::Max(0, [math]::Min(100, [int]$s.brightness)); $l.Speed = [math]::Max(0, [math]::Min(100, [int]$s.speed))
            $list.Add($l)
        }
    }
    [GlassDeckLights]::SetLooks($script:RgbPort, $list.ToArray())
}

# Saves one look for the given parts and shows it. A part that doesn't have the
# effect gets the closest one it has.
function Set-Looks($parts, [string]$effect, [string]$color, [int]$brightness, [int]$speed) {
    $k = Get-LightsConfig
    $looks = @(if ($k.PSObject.Properties['looks']) { @($k.looks) | Where-Object { $_ } })
    foreach ($p in $parts) {
        $use = switch ($effect) { 'rainbow' { 'rainbow', 'cycle', 'static' } 'wave' { 'wave', 'breathing', 'static' } 'off' { 'off' } default { $effect, 'static' } }
        $e = $use | Where-Object { $p.effects -contains $_ } | Select-Object -First 1
        if (-not $e) { continue }
        $looks = @($looks | Where-Object { $_.device -ne $p.device -or $_.zone -ne $p.zone })
        $looks += [pscustomobject]@{ device = $p.device; zone = $p.zone; effect = $e; color = $color.ToUpper(); brightness = $brightness; speed = $speed }
    }
    $k | Add-Member -Force -NotePropertyName looks -NotePropertyValue @($looks)
    Save-Config
    Send-Looks
}

function Get-SavedLooks {
    $c = $script:Config.controls
    if ($c.PSObject.Properties['lights'] -and $c.lights.PSObject.Properties['looks']) { @($c.lights.looks) | Where-Object { $_ } }
}

function Get-LightProfiles {
    $c = $script:Config.controls
    if ($c.PSObject.Properties['lights'] -and $c.lights.PSObject.Properties['profiles']) { @($c.lights.profiles) | Where-Object { $_ -and $_.name } }
}

function Get-LookKey($l) { "$($l.device)|$($l.zone)|$($l.effect)|$($l.color)|$($l.brightness)|$($l.speed)" }

# The profile whose looks are all showing right now, or ''.
function Get-ActiveProfile {
    $now = @(Get-SavedLooks | ForEach-Object { Get-LookKey $_ })
    foreach ($p in @(Get-LightProfiles)) {
        $looks = @(@($p.looks) | Where-Object { $_ })
        if ($looks.Count -and -not @($looks | Where-Object { $now -notcontains (Get-LookKey $_) }).Count) { return [string]$p.name }
    }
    ''
}

# op 'profile': {do: save, use or delete, name}. Saving under a name that
# exists replaces that profile.
function Invoke-LightProfile($b) {
    $name = ([string]$b.name).Trim()
    if ($name.Length -gt 24) { $name = $name.Substring(0, 24).Trim() }
    if (-not $name) { throw 'Give it a name.' }
    $all = @(Get-LightProfiles)
    $old = $all | Where-Object { $_.name -eq $name } | Select-Object -First 1
    $k = Get-LightsConfig
    switch ([string]$b.do) {
        'save' {
            $looks = @(Get-SavedLooks | ForEach-Object { $_.PSObject.Copy() })
            if (-not $looks.Count) { throw 'Pick an effect first, then save it.' }
            if ($old) { $old.looks = $looks; $old.name = $name }
            else {
                if ($all.Count -ge 12) { throw 'That''s 12 profiles already. Delete one first.' }
                $all += [pscustomobject]@{ name = $name; looks = $looks }
            }
            $k | Add-Member -Force -NotePropertyName profiles -NotePropertyValue @($all)
            Save-Config
            return "Saved $name"
        }
        'use' {
            if (-not $old) { throw "There's no profile called $name." }
            $new = @(@($old.looks) | Where-Object { $_ } | ForEach-Object { $_.PSObject.Copy() })
            # lights the profile doesn't know keep what they have
            $keep = @(Get-SavedLooks | Where-Object { $l = $_; -not @($new | Where-Object { $_.device -eq $l.device -and $_.zone -eq $l.zone }).Count })
            $k | Add-Member -Force -NotePropertyName looks -NotePropertyValue @($keep + $new)
            Save-Config
            Send-Looks
            return $old.name
        }
        'delete' {
            if (-not $old) { throw "There's no profile called $name." }
            $k | Add-Member -Force -NotePropertyName profiles -NotePropertyValue @($all | Where-Object { $_.name -ne $name })
            Save-Config
            return "Deleted $name"
        }
        default { throw 'Unknown lighting action.' }
    }
}

# The card's colour wheel: one colour on everything. $false if OpenRGB's SDK
# isn't there, and the caller has to use its command line.
function Set-AllLights([string]$hex) {
    $scan = [GlassDeckRgb]::Last
    if (-not $scan -or [string]$scan.Fault -ne 'None') { return $false }
    $parts = @(Get-LightParts)
    if (-not $parts.Count) { return $false }
    if ($hex -eq '000000') { Set-Looks $parts 'off' $hex 100 50 } else { Set-Looks $parts 'static' $hex 100 50 }
    $true
}

# GET /lights. ?fresh=1 looks again first: ask again while busy is true.
function Get-Lights([bool]$fresh) {
    if ($fresh -or -not [GlassDeckRgb]::Last) { [GlassDeckRgb]::StartScan($script:RgbPort) }
    $busy = [GlassDeckLights]::Busy -or [GlassDeckRgb]::Scanning
    $scan = [GlassDeckRgb]::Last
    [ordered]@{
        ready = [bool]$scan; ok = [bool]($scan -and [string]$scan.Fault -eq 'None'); busy = $busy
        error = [GlassDeckLights]::Error; room = [GlassDeckLights]::MarkerRoom; headers = @(Get-LightHeaders)
        effects = [RgbEffects]::All; parts = @(Get-LightParts)
        profiles = @(Get-LightProfiles | ForEach-Object { [string]$_.name }); profile = Get-ActiveProfile
    }
}

# The part of /state the Lighting card needs. $null until OpenRGB has answered.
function Get-LightsState {
    $scan = [GlassDeckRgb]::Last
    if (-not $scan -or [string]$scan.Fault -ne 'None') { return $null }
    $h = @(Get-LightHeaders)
    $p = @(Get-LightParts)
    $showing = @($p | ForEach-Object { if ($_.look) { $_.look.effect } else { '' } } | Select-Object -Unique)
    [ordered]@{
        parts     = $p.Count
        profile   = Get-ActiveProfile
        effect    = $(if ($showing.Count -gt 1) { 'mixed' } else { [string]$showing[0] })
        headers   = $h.Count
        dark      = @($h | Where-Object { $_.leds -eq 0 -and -not $_.empty }).Count
        unchecked = @($h | Where-Object { $_.leds -gt 0 -and -not $_.checked }).Count
    }
}

# POST /lights. Only queues the change: GET /lights says when it's done.
function Invoke-Lights($b) {
    $op = [string]$b.op
    if ($op -eq 'cancel') { [GlassDeckLights]::CancelMarker($script:RgbPort); return '' }
    if ($op -eq 'look') { return (Invoke-Look $b) }
    if ($op -eq 'profile') { return (Invoke-LightProfile $b) }
    $device = [string]$b.device; $zone = [string]$b.zone
    $h = @(Get-LightHeaders) | Where-Object { $_.device -eq $device -and $_.zone -eq $zone } | Select-Object -First 1
    if (-not $h) { throw "OpenRGB can't see that header right now." }
    $name = ([string]$b.name).Trim()
    if ($name.Length -gt 24) { $name = $name.Substring(0, 24) }
    switch ($op) {
        'find' {
            $at = [int]$b.at
            if ($at -lt 1 -or $at -gt [math]::Min([GlassDeckLights]::MarkerRoom, $h.max)) { throw "The marker can't go there." }
            $saved = Find-SavedHeader $device $zone
            if (-not $saved -or -not $saved.PSObject.Properties['before']) { [void](Set-SavedHeader $device $zone @{ before = $h.leds }); Save-Config }
            [GlassDeckLights]::ShowMarker($script:RgbPort, $device, $zone, $at)
            return ''
        }
        'set' {
            $leds = [int]$b.leds
            if ($leds -lt 1 -or $leds -gt $h.max) { throw "Pick a number from 1 to $($h.max)." }
            $s = Set-SavedHeader $device $zone @{ name = $name; leds = $leds; checked = $true; empty = $false }
            $s.PSObject.Properties.Remove('before'); Save-Config
            $hex = if ($script:RgbColor) { $script:RgbColor } else { 'FFFFFF' }
            [GlassDeckLights]::SetSize($script:RgbPort, $device, $zone, $leds, (ConvertTo-LightColor $hex))
            return "$(if ($name) { $name } else { $zone }): $leds LEDs"
        }
        'empty' {
            # a label only: it never takes LEDs away from a header that has them
            if ($h.leds -gt 0) { throw "$zone already has $($h.leds) LEDs set." }
            [void](Set-SavedHeader $device $zone @{ name = $name; leds = 0; checked = $false; empty = $true }); Save-Config
            [GlassDeckLights]::CancelMarker($script:RgbPort)
            return "${zone}: nothing plugged in"
        }
        default { throw 'Unknown lighting action.' }
    }
}

# op 'look': {all} or {device, zone}, with effect, color, brightness and speed
function Invoke-Look($b) {
    $effect = [string]$b.effect; $color = [string]$b.color
    if ([RgbEffects]::All -notcontains $effect) { throw 'Unknown effect.' }
    if ($color -notmatch '^[0-9A-Fa-f]{6}$') { throw 'Bad colour.' }
    $brightness = [int]$b.brightness; $speed = [int]$b.speed
    if ($brightness -lt 1 -or $brightness -gt 100 -or $speed -lt 0 -or $speed -gt 100) { throw 'Brightness and speed go up to 100.' }
    $parts = @(Get-LightParts)
    if (-not $b.all) { $parts = @($parts | Where-Object { $_.device -eq [string]$b.device -and $_.zone -eq [string]$b.zone }) }
    if (-not $parts.Count) { throw "OpenRGB can't see that light right now." }
    if (-not $b.all -and $parts[0].effects -notcontains $effect) { throw "$($parts[0].name) doesn't have that effect." }
    $guess = @($parts | Where-Object { $_.count -contains $effect })
    if ($guess.Count) { throw "Check the number of LEDs on $($guess[0].name) first." }
    Set-Looks $parts $effect $color $brightness $speed
    if ($b.all) { $script:RgbColor = $(if ($effect -eq 'off') { '000000' } else { $color.ToUpper() }) }
    ''
}

# After the PC woke up. Only tells the lighting thread.
function Show-LightsAgain { [GlassDeckLights]::ShowAgain() }

$script:LooksSent = $false
$script:LightsSlept = $null      # Get-SleptSeconds (GlassDeck.FanReset.ps1) the last time
$script:LightsSeen = $null
$script:LightsRepairs = 0       # gives up after a few, so it never argues with OpenRGB for ever

# Called between requests. Keeps the scan fresh and puts a header's size back if
# OpenRGB lost it, or if the PC went off while the header was being counted.
function Update-Lights {
    $slept = [double](Get-SleptSeconds)
    $woke = $null -ne $script:LightsSlept -and $slept - $script:LightsSlept -gt 5
    $script:LightsSlept = $slept
    if ($woke) { Show-LightsAgain }
    # the looks from before the restart; the worker waits for OpenRGB by itself
    if (-not $script:LooksSent) {
        $script:LooksSent = $true
        $k = $script:Config.controls
        if ($k.PSObject.Properties['lights'] -and $k.lights.PSObject.Properties['looks'] -and @($k.lights.looks).Count) {
            Send-Looks
            $colors = @($k.lights.looks | ForEach-Object { [string]$_.color } | Select-Object -Unique)
            if ($colors.Count -eq 1 -and -not $script:RgbColor) { $script:RgbColor = $colors[0] }
        }
    }
    $last = [GlassDeckRgb]::Last
    $good = $last -and [string]$last.Fault -eq 'None' -and $last.Devices.Count
    if (-not $last -or ([datetime]::UtcNow - $last.At).TotalSeconds -gt $(if ($good) { 300 } else { 15 })) { [GlassDeckRgb]::StartScan($script:RgbPort) }
    if (-not $good -or $last.Detecting -or $last.At -eq $script:LightsSeen) { return }
    if ([GlassDeckLights]::Busy -or [GlassDeckLights]::Counting) { return }
    $script:LightsSeen = $last.At
    foreach ($d in $last.Devices) {
        foreach ($z in $d.Zones) {
            $h = if ($z.Resizable) { Find-SavedHeader $d.Name $z.Name }
            if (-not $h) { continue }
            $want = $null
            if ($h.PSObject.Properties['before']) {
                if ($z.Leds -eq [int]$h.before) { $h.PSObject.Properties.Remove('before'); Save-Config }
                else { $want = [int]$h.before }
            } elseif ($z.Leds -eq 0 -and [int]$h.leds -gt 0) { $want = [int]$h.leds }
            if ($null -ne $want -and $script:LightsRepairs -lt 5) {
                $script:LightsRepairs++
                [GlassDeckLights]::SetSize($script:RgbPort, $d.Name, $z.Name, $want, 0xFFFFFF)
            }
        }
    }
}
