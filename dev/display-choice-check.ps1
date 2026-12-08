# Which way of capturing Extra Display picks (GlassDeckChoice), with a pretend
# clock: CI has no Direct3D, so the real ways can't be made to fail there.
$ErrorActionPreference = 'Stop'
$pc = Join-Path (Split-Path $PSScriptRoot -Parent) 'pc'
$line = @(Get-Content (Join-Path $pc 'GlassDeck.ps1') | Where-Object { $_ -match 'Add-Type' -and $_ -match 'GlassDeck\.Display\.cs' })
if ($line.Count -ne 1) { throw 'Where does GlassDeck.ps1 compile GlassDeck.Display.cs?' }
. ([scriptblock]::Create($line[0].Replace('$PSScriptRoot', '$pc')))
function Check($what, $is, $want) { if ($is -ne $want) { throw "FAILED: $what (is $is, should be $want)" }; Write-Host "ok: $what" }

$c = New-Object GlassDeckChoice
$c.Worked(0, 1000)
$c.Failed(0, 3, 0, 5000); Check 'a short failure keeps the one that worked' $c.Current 0
$c.Failed(0, 3, 0, 15900); Check 'still, just before 15 s' $c.Current 0
$c.Failed(0, 3, 0, 16100); Check 'after 15 s the next one gets a try' $c.Current 1
$c.Failed(1, 3, 0, 16500); Check 'one that never worked is left at once' $c.Current 2
$c.Worked(2, 17000)
Check 'a fallback stays at first' $c.TryBest(46900) $false
Check 'after 30 s the best is tried again' $c.TryBest(47100) $true
Check 'that is the first' $c.Current 0
$c.Worked(2, 47200); $c.Failed(0, 3, 0, 48000); Check "the fallback's last picture doesn't count for the best" $c.Current 1
$c.Failed(1, 3, 0, 48500); $c.Worked(2, 49000)
Check 'the next wait is twice as long' $c.TryBest(108900) $false
Check 'and then it is tried again' $c.TryBest(109100) $true
$c.Worked(0, 110000); Check 'the best stays once it works' $c.TryBest(9999999) $false
$c.Failed(0, 3, 200000, 210000); Check 'a new connection gives it 15 s too' $c.Current 0

$n = New-Object GlassDeckChoice
$n.Failed(0, 3, 0, 6000); $n.Failed(1, 3, 7000, 13000)
Check 'a reconnect before the first picture goes on where it was' $n.Current 2
Check 'nothing has worked yet' $n.EverWorked $false
Write-Host 'All capture choice checks passed'
