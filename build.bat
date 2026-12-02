@echo off
setlocal
cd /d "%~dp0"

echo [EasyGit] release build...
cargo build --release
if errorlevel 1 (
    echo Build failed.
    exit /b 1
)

if not exist dist mkdir dist
copy /Y "target\release\easygit.exe" "dist\easygit.exe" >nul
if errorlevel 1 echo [EasyGit] warning: dist\easygit.exe is in use by a running process.

rem Keep the copy used by the Explorer context menu in sync, so a rebuild does
rem not require re-running install-context-menu.bat.
if exist "%LOCALAPPDATA%\EasyGit\easygit.exe" (
    powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\sync-installed.ps1"
    if errorlevel 1 echo [EasyGit] warning: installed copy was not updated.
)

echo.
echo Done: %~dp0dist\easygit.exe
endlocal
