# Полностью убирает EasyGit с компьютера:
#  - пункт «Открыть в EasyGit» из контекстного меню;
#  - запись Win+R -> easygit;
#  - установленную копию программы (%LOCALAPPDATA%\EasyGit);
#  - настройки и кеш (%APPDATA%\EasyGit).
# Права администратора не нужны: всё лежит в профиле пользователя.
#
# Скрипт самодостаточен (его копия ставится в %LOCALAPPDATA%\EasyGit) и не должен
# зависеть от файлов проекта. Подробности: docs/shell-integration.md

$ErrorActionPreference = "SilentlyContinue"

if (Get-Process easygit -ErrorAction SilentlyContinue) {
    Write-Host "EasyGit сейчас запущен — закройте его и повторите." -ForegroundColor Yellow
    Write-Host ""
    Write-Host "Нажмите Enter, чтобы закрыть окно."
    [void][Console]::ReadLine()
    exit 1
}

$keys = @(
    "HKCU:\Software\Classes\Directory\shell\EasyGit",
    "HKCU:\Software\Classes\Directory\Background\shell\EasyGit",
    "HKCU:\Software\Classes\Drive\shell\EasyGit",
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\easygit.exe"
)
foreach ($k in $keys) {
    if (Test-Path $k) { Remove-Item -Path $k -Recurse -Force }
}

$settings = Join-Path $env:APPDATA "EasyGit"
if (Test-Path $settings) { Remove-Item -Path $settings -Recurse -Force }

$local = Join-Path $env:LOCALAPPDATA "EasyGit"
$removed_exe = $false
if (Test-Path $local) {
    Remove-Item (Join-Path $local "easygit.exe") -Force
    $removed_exe = -not (Test-Path (Join-Path $local "easygit.exe"))
    # Папку удаляем отдельным процессом чуть позже: так чистится и сам деинсталлятор.
    Start-Process -WindowStyle Hidden -FilePath "cmd.exe" -ArgumentList '/c', ('ping -n 3 127.0.0.1 >nul & rmdir /s /q "{0}"' -f $local)
}

Write-Host ""
Write-Host "EasyGit удалён:" -ForegroundColor Green
Write-Host "  - пункт контекстного меню и запись Win+R"
Write-Host "  - настройки в $settings"
if ($removed_exe) { Write-Host "  - программа в $local" }
Write-Host ""
Write-Host "Папку проекта можно удалять — она больше нигде не прописана."
Write-Host ""
Write-Host "Нажмите Enter, чтобы закрыть окно."
[void][Console]::ReadLine()
