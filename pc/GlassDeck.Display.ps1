# Extra Display: the tablet as one more monitor. GlassDeck.Display.cs streams
# it on its own threads; these functions only start it, stop it and say how it
# is. Dot-sourced by GlassDeck.ps1. The protocol is in docs/DISPLAY.md.

$DisplayPort = 8789
$script:DisplayStream = $null

function Get-DisplayFfmpeg {
    $exe = Join-Path (Split-Path $PSScriptRoot -Parent) 'tools\ffmpeg\ffmpeg.exe'
    if (Test-Path -LiteralPath $exe) { $exe } else { $null }
}

# CI has no virtual monitor: GLASSDECK_DISPLAY_TEST=1 streams the main one.
function Test-DisplayTestMode { $env:GLASSDECK_DISPLAY_TEST -eq '1' }

# Why Extra Display can't run on this PC, or nothing when it can.
function Get-DisplayProblem {
    if (-not (Get-DisplayFfmpeg) -or -not (Test-DisplayTestMode)) { 'Extra Display is not set up on this PC yet.' }
}

function Get-Display {
    $problem = Get-DisplayProblem
    $s = $script:DisplayStream
    $on = [bool]($s -and $s.Running)
    [ordered]@{
        supported = -not $problem
        reason    = $(if ($problem) { $problem } else { '' })
        driver    = $false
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
                $screen = [System.Windows.Forms.Screen]::PrimaryScreen
                $m = New-Object GlassDeckMonitor
                $m.Device = $screen.DeviceName
                $m.X = $screen.Bounds.X; $m.Y = $screen.Bounds.Y
                $m.Width = $screen.Bounds.Width; $m.Height = $screen.Bounds.Height
                $m.FindOutput()
                $script:DisplayStream = New-Object GlassDeckStream((Get-DisplayFfmpeg), $m.Pipelines($fps), $m.Width, $m.Height, $DisplayPort)
                $script:DisplayAsked = $asked
            }
            $s = $script:DisplayStream
            return [ordered]@{ port = $s.Port; token = $s.NewToken(); width = $s.Width; height = $s.Height }
        }
        default { throw 'Unknown display request.' }
    }
}
