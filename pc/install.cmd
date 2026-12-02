@echo off
rem Double-click this once. It asks for admin, sets GlassDeck up and shows the PIN.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
