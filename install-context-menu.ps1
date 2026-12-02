# Включает запуск EasyGit из проводника:
#  - «Открыть в EasyGit» в контекстном меню папки, пустого места в папке и диска;
#  - Win+R -> easygit.
# Всё пишется в HKCU, права администратора не нужны.
#
# Архитектура, инварианты и чек-лист изменений: docs/shell-integration.md

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path

$src = @(
    (Join-Path $root "dist\easygit.exe"),
    (Join-Path $root "target\release\easygit.exe")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if (-not $src) {
    Write-Host "Не найден easygit.exe. Сначала запустите build.bat." -ForegroundColor Yellow
    exit 1
}

$dest = Join-Path $env:LOCALAPPDATA "EasyGit"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item $src (Join-Path $dest "easygit.exe") -Force
$exe = Join-Path $dest "easygit.exe"

# Иконка для контекстного меню: у exe нет встроенного ресурса, поэтому меню
# ссылается на отдельный .ico рядом с установленной копией.
$iconSrc = Join-Path $root "assets\easygit.ico"
$icon = $exe
if (Test-Path $iconSrc) {
    $icon = Join-Path $dest "easygit.ico"
    Copy-Item $iconSrc $icon -Force
}

# Копия деинсталлятора кладётся рядом с программой: она останется,
# даже если папку проекта удалить.
Copy-Item (Join-Path $root "uninstall-context-menu.ps1") (Join-Path $dest "uninstall-easygit.ps1") -Force
$wrapper = "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0uninstall-easygit.ps1`"`r`n"
Set-Content -Path (Join-Path $dest "uninstall-easygit.bat") -Value $wrapper -Encoding ASCII

function Set-Verb([string]$key, [string]$arg) {
    $base = "HKCU:\Software\Classes\$key\shell\EasyGit"
    New-Item -Force -Path $base | Out-Null
    Set-Item -Path $base -Value "Открыть в EasyGit"
    Set-ItemProperty -Path $base -Name "Icon" -Value "`"$icon`""
    New-Item -Force -Path "$base\command" | Out-Null
    Set-Item -Path "$base\command" -Value "`"$exe`" `"$arg`""
}

Set-Verb "Directory" '%1'
Set-Verb "Directory\Background" '%V'
Set-Verb "Drive" '%1'

$appPaths = "HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\easygit.exe"
New-Item -Force -Path $appPaths | Out-Null
Set-Item -Path $appPaths -Value $exe
Set-ItemProperty -Path $appPaths -Name "Path" -Value $dest

Write-Host ""
Write-Host "Готово: EasyGit добавлен в контекстное меню папок." -ForegroundColor Green
Write-Host "Программа: $exe"
Write-Host ""
Write-Host "Как открыть:"
Write-Host "  • правый клик по папке        -> «Открыть в EasyGit»"
Write-Host "  • правый клик внутри папки    -> «Открыть в EasyGit»"
Write-Host "  • Win+R, набрать easygit      -> запуск"
Write-Host ""
Write-Host "Windows 11: пункт лежит в «Показать дополнительные параметры»." -ForegroundColor DarkGray
Write-Host "Отключить: uninstall-context-menu.bat"
