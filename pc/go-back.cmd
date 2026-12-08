@echo off
rem The update copies this next to the old version, as "Go back to this version.cmd".
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0go-back.ps1"
exit /b %errorlevel%
