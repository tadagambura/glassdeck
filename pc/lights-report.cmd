@echo off
rem Double-click this when some lights don't change. It only looks: it writes what
rem OpenRGB can see to "GlassDeck lights.txt" on the desktop and opens it.
if not exist "%~dp0lights-report.ps1" goto inzip
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0lights-report.ps1" -Open
if errorlevel 1 pause
exit /b

:inzip
echo.
echo   GlassDeck is still inside the ZIP file, so it can't run from here.
echo   Right-click the ZIP, choose "Extract All...", and run this from the extracted "pc" folder.
echo.
pause
exit /b 1
