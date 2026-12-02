@echo off
rem Runs GlassDeck in this window (handy for testing; install.cmd makes it start by itself).
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0GlassDeck.ps1"
pause
