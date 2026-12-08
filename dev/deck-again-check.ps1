# Launching the deck app again has to show the window that's open, not start a
# second copy. Says what both sides did when it doesn't.
param([string]$App, [int]$Times = 1)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
[DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool IsHungAppWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
'@
$App = (Resolve-Path $App).Path
$logs = Join-Path ([IO.Path]::GetTempPath()) 'deck-again'
function Running { @(Get-Process glassdeck-deck -ErrorAction SilentlyContinue) }
function WaitFor($what, [scriptblock]$ok) {
  for ($i = 0; $i -lt 120; $i++) { if (& $ok) { return }; Start-Sleep -Milliseconds 500 }
  throw "Timed out waiting for: $what (running: $((Running).Count))"
}
function Describe($h) {
  $c = [Text.StringBuilder]::new(200); $t = [Text.StringBuilder]::new(200)
  [void][W.U]::GetClassName($h, $c, 200); [void][W.U]::GetWindowText($h, $t, 200)
  "window $h class '$c' title '$t' exists $([W.U]::IsWindow($h)) minimised $([W.U]::IsIconic($h)) hung $([W.U]::IsHungAppWindow($h))"
}
$failed = 0
for ($n = 1; $n -le $Times; $n++) {
  Remove-Item $logs -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory $logs | Out-Null
  $h = [IntPtr]::Zero; $took = 'not launched'
  try {
    # five quick taps, like during a slow login
    1..5 | ForEach-Object { Start-Process $App -RedirectStandardError "$logs\$_.txt" }
    WaitFor 'one copy with a window' { $r = Running; $r.Count -eq 1 -and $r[0].MainWindowHandle -ne 0 }
    Start-Sleep 3
    $first = Running
    if ($first.Count -ne 1) { throw "$($first.Count) copies are running" }
    $h = $first[0].MainWindowHandle
    $start = Describe $h
    [W.U]::ShowWindow($h, 6) | Out-Null
    WaitFor 'the window to minimise' { [W.U]::IsIconic($h) }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $again = Start-Process $App -PassThru -RedirectStandardError "$logs\again.txt"
    if (-not $again.WaitForExit(30000)) { throw 'The second launch is still running' }
    $took = "$($clock.ElapsedMilliseconds) ms"      # 10 s: the open copy didn't take the message
    WaitFor 'the open window to come back' { -not [W.U]::IsIconic($h) }
    $now = Running
    if ($now.Count -ne 1 -or $now[0].Id -ne $first[0].Id) { throw 'The first copy was replaced or joined' }
    Write-Host "$n. One copy, and launching again restored its window (second launch: $took)"
  } catch {
    $failed++
    Write-Host "$n. FAILED: $($_.Exception.Message)"
    Write-Host "   second launch: $took"
    Write-Host "   at the start: $start"
    Write-Host "   now: $(Describe $h)"
    Running | ForEach-Object { $_.Refresh(); Write-Host "   copy $($_.Id): main $(Describe $_.MainWindowHandle)" }
    Get-ChildItem $logs | ForEach-Object { $f = $_.Name; Get-Content $_.FullName | ForEach-Object { Write-Host "   $f $_" } }
  } finally { Running | Stop-Process -Force; Start-Sleep -Milliseconds 500 }
}
if ($failed) { throw "Failed $failed of $Times times" }
