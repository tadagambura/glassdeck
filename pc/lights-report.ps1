#Requires -Version 5.1
<#
  Looks at what OpenRGB can see and writes it to a text file. It changes no
  lights and no settings, needs no admin, and works without GlassDeck running.
  Double-click lights-report.cmd, or:
    powershell -ExecutionPolicy Bypass -File lights-report.ps1 -Out report.txt
#>
param(
    [string]$Out = (Join-Path ([Environment]::GetFolderPath('Desktop')) 'GlassDeck lights.txt'),
    [int]$Port = 6742,
    [switch]$Open
)
$ErrorActionPreference = 'Stop'
Add-Type -Path (Join-Path $PSScriptRoot 'GlassDeck.Rgb.cs') -IgnoreWarnings
. (Join-Path $PSScriptRoot 'GlassDeck.Rgb.ps1')

$cfg = Join-Path $PSScriptRoot 'config.json'
if (Test-Path $cfg) { $script:Config = Get-Content $cfg -Raw -Encoding UTF8 | ConvertFrom-Json }

Write-Host 'Looking at the lights (this changes nothing)...'
$text = @(Format-LightsReport (ConvertTo-LightsReport ([GlassDeckRgb]::Scan($Port))))
$text | Set-Content -Path $Out -Encoding UTF8
$text | ForEach-Object { Write-Host $_ }
Write-Host ''
Write-Host "Saved to $Out" -ForegroundColor Green
if ($Open) { Start-Process notepad.exe "`"$Out`"" }
