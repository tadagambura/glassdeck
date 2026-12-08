@echo off
rem Runs GlassDeck in this window, for testing. It stops when this window closes.
rem To have it start by itself and run hidden, double-click install.cmd instead.
if not exist "%~dp0GlassDeck.ps1" goto inzip
echo.
echo   Test mode: GlassDeck runs only while this window stays open.
echo   To keep it running in the background and start it with Windows, close this and double-click install.cmd.
echo.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0GlassDeck.ps1"
pause
exit /b

:inzip
echo.
echo   GlassDeck is still inside the ZIP file, so it can't run from here.
echo.
echo   1. Close this window.
echo   2. Right-click the ZIP you downloaded and choose "Extract All...".
echo   3. New to GlassDeck? Extract it to C:\GlassDeck
echo      Updating? Extract it to any other folder, not over the old one.
echo   4. In the extracted folder, open "pc" and double-click install.cmd
echo.
pause
exit /b 1
