#Requires -Version 5.1
# Puts the GlassDeck from before an update back. Runs from the folder the update
# made: the old pc folder is inside it, the one in use is next to it.
$ErrorActionPreference = 'Stop'
$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    return
}
$code = 1
try {
    . (Join-Path $PSScriptRoot 'install.update.ps1')
    $copy = @(Get-ChildItem -LiteralPath $PSScriptRoot -Directory | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'GlassDeck.ps1') })
    if ($copy.Count -ne 1) { throw 'Run "Go back to this version.cmd" in the folder the update made.' }
    $pc = Join-Path (Split-Path $PSScriptRoot -Parent) $copy[0].Name
    $copy = $copy[0].FullName
    if (-not (Test-Path -LiteralPath (Join-Path $pc 'GlassDeck.ps1'))) { throw "GlassDeck isn't in $pc any more." }
    $was = Get-GlassDeckVersion $copy

    Write-Host ''
    Write-Host "  This puts GlassDeck $was back, with the settings it had before the update." -ForegroundColor Cyan
    Write-Host '  What you changed on the tablet since then is not used any more, but kept in config.newer.json.'
    Write-Host '  Extra Display is removed, because the old version does not have it.'
    Write-Host ''
    do { $a = (Read-Host '  Go back? Type yes or no').Trim() } until ($a -match '^(y|yes|n|no)$')
    if ($a -match '^n') { $code = 0; return }

    Stop-GlassDeck $pc
    # Apps that PC audio turned down get their own volume back, as in uninstall.ps1:
    # the old version can't do that. The file stays while some of them are closed.
    $volumes = Join-Path $pc 'app-volumes.txt'
    if (Test-Path -LiteralPath $volumes) {
        try {
            Add-Type -Path (Join-Path $pc 'GlassDeck.Audio.cs'), (Join-Path $pc 'GlassDeck.Mix.cs') -IgnoreWarnings
            (New-Object GlassDeckPcLevel (New-Object GlassDeckWindowsApps), $volumes).Tick()
        } catch { }
        if (Test-Path -LiteralPath $volumes) { Write-Host '  Some apps were closed and may still be quiet: turn them up in Settings > System > Sound > Volume mixer.' -ForegroundColor DarkYellow }
    }
    $display = Join-Path $pc 'install.display.ps1'
    if (Test-Path -LiteralPath $display) {
        try { . $display; Remove-GlassDeckDisplay } catch { Write-Warning "Extra Display wasn't removed completely: $($_.Exception.Message)" }
    }
    $cable = @(Get-PnpDevice -Class MEDIA -ErrorAction SilentlyContinue | Where-Object { $_.FriendlyName -like 'VB-Audio Virtual Cable*' }).Count
    $config = Join-Path $pc 'config.json'
    if (Test-Path -LiteralPath $config) { [IO.File]::Copy($config, (Join-Path $pc 'config.newer.json'), $true) }
    $files = @(Get-ChildItem -LiteralPath $copy -Recurse -File -Force | Where-Object { $_.Name -eq 'config.json' -or -not (Test-GlassDeckOwnFile $_.Name) } | ForEach-Object { $_.FullName.Substring($copy.Length + 1) })
    # what only the newer version has; that is still in the ZIP it came from
    foreach ($f in @(Get-GlassDeckFiles $pc)) { if ($files -notcontains $f) { Remove-Item -LiteralPath (Join-Path $pc $f) -Force } }
    Copy-GlassDeckFiles $copy $pc $files
    # The tablet knows this PC by these two now. The old version ignores and keeps
    # them, and after another update the tablet still accepts the PC.
    $then = Get-Content -LiteralPath $config -Raw -Encoding UTF8 | ConvertFrom-Json
    $newer = Join-Path $pc 'config.newer.json'
    if (Test-Path -LiteralPath $newer) {
        $now = Get-Content -LiteralPath $newer -Raw -Encoding UTF8 | ConvertFrom-Json
        foreach ($k in 'pcId', 'pairKey') { if ($now.$k -and -not $then.$k) { $then | Add-Member -NotePropertyName $k -NotePropertyValue $now.$k -Force } }
        ConvertTo-Json -InputObject $then -Depth 20 | Set-Content -LiteralPath $config -Encoding UTF8
    }
    # effects the new version set per fan header would override the old one's colours
    if (Get-ScheduledTask -TaskName 'GlassDeck Lighting' -ErrorAction SilentlyContinue) {
        Stop-ScheduledTask -TaskName 'GlassDeck Lighting'
        Get-Process OpenRGB -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-ScheduledTask -TaskName 'GlassDeck Lighting'
        Write-Host '  If the lights are off now, pick a colour on the tablet.'
    }
    Start-ScheduledTask -TaskName 'GlassDeck'
    if ($cable) {
        Write-Host '  VB-CABLE stays installed, but the old version does not use it. In Discord, pick your own'
        Write-Host '  microphone as the input device again, or friends will not hear you.'
    }
    if (Wait-GlassDeck $pc) {
        Write-Host "  GlassDeck $was is running again." -ForegroundColor Green
        Write-Host "  If the tablet doesn't connect: open its Settings, enter the PIN $($then.pin) and tap Connect." -ForegroundColor Yellow
        $code = 0
    } else { Write-Host "  GlassDeck $was is back, but doesn't answer yet. Restart the PC." -ForegroundColor Yellow }
} catch {
    Write-Host "  $($_.Exception.Message)" -ForegroundColor Red
} finally {
    Read-Host 'Press Enter to close' | Out-Null
    exit $code
}
