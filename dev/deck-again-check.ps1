# Launching the deck app again has to show the window that's open, not start a
# second copy. Says what both sides did when it doesn't.
# -Early does it while the app is still loading: its window is there, but the app
# can't find it before its browser part has started (seconds, on a fresh PC).
param([string]$App, [int]$Times = 1, [switch]$Early)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
[DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
[DllImport("user32.dll")] public static extern bool IsHungAppWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
'@
$App = (Resolve-Path $App).Path
$logs = Join-Path ([IO.Path]::GetTempPath()) 'deck-again'
function Running { @(Get-Process glassdeck-deck -ErrorAction SilentlyContinue) }
function WaitFor($what, [scriptblock]$ok) {
  for ($i = 0; $i -lt 600; $i++) { if (& $ok) { return }; Start-Sleep -Milliseconds 100 }
  throw "Timed out waiting for: $what (running: $((Running).Count))"
}
function Describe($h) {
  $c = [Text.StringBuilder]::new(200); $t = [Text.StringBuilder]::new(200)
  [void][W.U]::GetClassName($h, $c, 200); [void][W.U]::GetWindowText($h, $t, 200)
  "window $h class '$c' title '$t' exists $([W.U]::IsWindow($h)) minimised $([W.U]::IsIconic($h)) hung $([W.U]::IsHungAppWindow($h))"
}
# The deck's own window. Not MainWindowHandle: the app also has helper windows that
# count as visible, and while it starts one of those can be the "main" one.
function DeckWindow($id) {
  $h = [IntPtr]::Zero
  while (($h = [W.U]::FindWindowEx([IntPtr]::Zero, $h, [NullString]::Value, 'GlassDeck')) -ne [IntPtr]::Zero) {
    $owner = [uint32]0; [void][W.U]::GetWindowThreadProcessId($h, [ref]$owner)
    if ($owner -eq $id -and [W.U]::IsWindowVisible($h)) { return $h }
  }
  [IntPtr]::Zero
}
$failed = 0
for ($n = 1; $n -le $Times; $n++) {
  Remove-Item $logs -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory $logs | Out-Null
  $h = [IntPtr]::Zero; $took = 'not launched'; $start = ''
  try {
    if ($Early) {
      Remove-Item "$env:LOCALAPPDATA\org.glassdeck.deck" -Recurse -Force -ErrorAction SilentlyContinue   # loads slower
      $first = @(Start-Process $App -PassThru -RedirectStandardError "$logs\1.txt")
      for ($i = 0; $i -lt 6000 -and $h -eq [IntPtr]::Zero; $i++) { $h = DeckWindow $first[0].Id; Start-Sleep -Milliseconds 5 }
      if ($h -eq [IntPtr]::Zero) { throw 'The GlassDeck window never came' }
    } else {
      # five quick taps, like during a slow login
      1..5 | ForEach-Object { Start-Process $App -RedirectStandardError "$logs\$_.txt" }
      WaitFor 'one copy with a window' { $r = Running; $r.Count -eq 1 -and $r[0].MainWindowHandle -ne 0 }
      Start-Sleep 3
      $first = Running
      if ($first.Count -ne 1) { throw "$($first.Count) copies are running" }
      WaitFor 'the GlassDeck window' { (DeckWindow $first[0].Id) -ne [IntPtr]::Zero }
      $h = DeckWindow $first[0].Id
    }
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
  } finally {
    Running | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    Get-ChildItem $logs | ForEach-Object { $f = $_.Name; Get-Content $_.FullName | ForEach-Object { Write-Host "   $f $_" } }
  }
}
if ($failed) { throw "Failed $failed of $Times times" }
