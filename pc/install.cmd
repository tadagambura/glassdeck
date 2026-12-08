@echo off
rem Double-click this once. It asks for admin, sets GlassDeck up and shows the PIN.
rem After that GlassDeck starts by itself, hidden, every time you log on.
if not exist "%~dp0GlassDeck.ps1" goto inzip
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
exit /b %errorlevel%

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
