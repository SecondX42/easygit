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
echo.
echo Done: %~dp0dist\easygit.exe
endlocal
