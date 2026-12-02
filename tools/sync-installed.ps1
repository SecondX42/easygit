# Обновляет установленную копию EasyGit (%LOCALAPPDATA%\EasyGit\easygit.exe)
# после сборки. Вызывается из build.bat, если установка уже выполнена.
#
# Если установленная копия запущена, она закрывается: иначе Windows не даст
# перезаписать exe. Приложение только читает репозиторий, терять нечего.
#
# Заодно обновляет easygit.ico и ссылки Icon в уже созданных ключах меню:
# после пересборки иконка не должна требовать повторной установки.

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$src = Join-Path $root "dist\easygit.exe"
$dir = Join-Path $env:LOCALAPPDATA "EasyGit"
$dest = Join-Path $dir "easygit.exe"

function Update-MenuIcon {
    $iconSrc = Join-Path $root "assets\easygit.ico"
    if (-not (Test-Path $iconSrc)) { return }
    $icon = Join-Path $dir "easygit.ico"
    Copy-Item $iconSrc $icon -Force
    $value = "`"$icon`""
    foreach ($k in @(
        "HKCU:\Software\Classes\Directory\shell\EasyGit",
        "HKCU:\Software\Classes\Directory\Background\shell\EasyGit",
        "HKCU:\Software\Classes\Drive\shell\EasyGit"
    )) {
        if (-not (Test-Path $k)) { continue }
        $cur = $null
        try { $cur = (Get-ItemProperty -Path $k -Name Icon -ErrorAction Stop).Icon } catch { }
        if ($cur -ne $value) {
            Set-ItemProperty -Path $k -Name Icon -Value $value
        }
    }
}

if (-not (Test-Path $dest)) {
    Write-Host "[EasyGit] installed copy not found; run install-context-menu.bat once." -ForegroundColor DarkGray
    exit 0
}
if (-not (Test-Path $src)) {
    Write-Host "[EasyGit] dist\easygit.exe not found; build first." -ForegroundColor Yellow
    exit 1
}

$closed = $false
for ($i = 0; $i -lt 12; $i++) {
    try {
        Copy-Item $src $dest -Force -ErrorAction Stop
        try { Update-MenuIcon } catch { }
        if ($closed) {
            Write-Host "[EasyGit] installed copy updated (running app was closed)." -ForegroundColor Green
        } else {
            Write-Host "[EasyGit] installed copy updated: $dest" -ForegroundColor Green
        }
        exit 0
    } catch {
        $running = @(Get-Process -Name easygit -ErrorAction SilentlyContinue | Where-Object {
            try { $_.Path -eq $dest } catch { $false }
        })
        if ($running.Count -gt 0) {
            if (-not $closed) {
                Write-Host "[EasyGit] closing running EasyGit to update installed copy..." -ForegroundColor Yellow
            }
            $running | Stop-Process -Force -ErrorAction SilentlyContinue
            $closed = $true
            Start-Sleep -Milliseconds 400
        } else {
            Start-Sleep -Milliseconds 250
        }
    }
}

Write-Host "[EasyGit] could not update $dest (file is locked)." -ForegroundColor Red
exit 1
