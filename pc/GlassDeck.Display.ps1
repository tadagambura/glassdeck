# Extra Display: the tablet as one more monitor. GlassDeck.Display.cs streams
# it on its own threads; these functions only start it, stop it and say how it
# is. Dot-sourced by GlassDeck.ps1. The protocol is in docs/DISPLAY.md.

$DisplayPort = 8789
$script:DisplayStream = $null

function Get-DisplayFfmpeg {
    $exe = Join-Path (Split-Path $PSScriptRoot -Parent) 'tools\ffmpeg\ffmpeg.exe'
    if (Test-Path -LiteralPath $exe) { $exe } else { $null }
}

# install.display.ps1 puts the helper there once the driver is in.
function Test-DisplayDriver { Test-Path -LiteralPath (Join-Path $env:ProgramFiles 'GlassDeck Display\GlassDeckDisplay.exe') }

# For CI without the driver: GLASSDECK_DISPLAY_TEST=1 streams the main monitor.
function Test-DisplayTestMode { $env:GLASSDECK_DISPLAY_TEST -eq '1' }

# Why Extra Display can't run on this PC, or nothing when it can.
function Get-DisplayProblem {
    if (-not (Get-DisplayFfmpeg) -or -not ((Test-DisplayDriver) -or (Test-DisplayTestMode))) {
        'Extra Display is not set up on this PC yet. Run install.cmd on the PC and answer yes to Extra Display.'
    }
}

function Get-Display {
    $problem = Get-DisplayProblem
    $s = $script:DisplayStream
    $on = [bool]($s -and $s.Running)
    [ordered]@{
        supported = -not $problem
        reason    = $(if ($problem) { $problem } else { '' })
        driver    = Test-DisplayDriver
        running   = $on
        width     = $(if ($on) { $s.Width } else { 0 })
        height    = $(if ($on) { $s.Height } else { 0 })
    }
}

function Stop-Display([string]$reason = 'GlassDeck stopped on the PC.') {
    if ($script:DisplayStream) { $script:DisplayStream.Stop($reason) }
    $script:DisplayStream = $null
    $script:DisplayAsked = $null
}

function Invoke-Display($b) {
    switch ([string]$b.op) {
        'stop' {
            Stop-Display 'The display was closed.'
            return [ordered]@{ ok = $true }
        }
        'start' {
            $problem = Get-DisplayProblem
            if ($problem) { throw $problem }
            $w = [int]$b.width; $h = [int]$b.height
            $fps = if ($b.fps) { [int]$b.fps } else { 60 }
            if ($w -lt 640 -or $w -gt 3840 -or $h -lt 480 -or $h -gt 2160) { throw "The display can't be $w x $h." }
            $fps = [math]::Max(15, [math]::Min(60, $fps))
            $asked = "${w}x$h@$fps"
            # the same size again is a reconnect: keep the monitor and its windows
            if (-not ($script:DisplayStream -and $script:DisplayStream.Running -and $script:DisplayAsked -eq $asked)) {
                Stop-Display 'The display is starting again.'
                try {
                    $script:DisplayStream = if (Test-DisplayTestMode) {
                        $m = [GlassDeckMonitor]::At([System.Windows.Forms.Screen]::PrimaryScreen.DeviceName)
                        New-Object GlassDeckStream((Get-DisplayFfmpeg), $m, $fps, $DisplayPort)
                    } else {
                        # doesn't wait for the monitor, which takes a few seconds on its own thread
                        New-Object GlassDeckStream((Get-DisplayFfmpeg), ($w -band -bnot 1), ($h -band -bnot 1), $fps, $DisplayPort)
                    }
                } catch { throw $_.Exception.GetBaseException().Message }   # without 'Exception calling ".ctor"'
                $script:DisplayAsked = $asked
            }
            $s = $script:DisplayStream
            return [ordered]@{ port = $s.Port; token = $s.NewToken(); width = $s.Width; height = $s.Height; relative_pointer = $true }
        }
        default { throw 'Unknown display request.' }
    }
}
