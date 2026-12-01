$ErrorActionPreference = "Stop"
$dir = "$env:TEMP\easygit-demo"
if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
New-Item -ItemType Directory -Path $dir | Out-Null

function G { $ErrorActionPreference = "Continue"; & git -C $dir @args 2>&1 | Out-Null }

G init -b main
G config user.name "Анна Смирнова"
G config user.email "anna@example.com"
G config commit.gpgsign false

$msgs = @(
  "Инициализация проекта",
  "Добавлен README со структурой",
  "Базовая вёрстка главного экрана",
  "Подключена тема оформления",
  "Исправлена опечатка в заголовке",
  "Вынесены цвета в отдельный модуль",
  "Добавлены горячие клавиши",
  "Оптимизирована отрисовка списка",
  "Обновлены иконки навигации",
  "Мелкие правки по ревью",
  "Добавлен экспорт настроек",
  "Починен скролл на трекпаде"
)

for ($i = 0; $i -lt 12; $i++) {
  Add-Content -Path "$dir\src.txt" -Value "line $i"
  G add -A
  $auth = if ($i % 3 -eq 0) { "Дмитрий Ковалёв" } else { "Анна Смирнова" }
  $email = if ($i % 3 -eq 0) { "dmitry@example.com" } else { "anna@example.com" }
  $env:GIT_AUTHOR_NAME = $auth
  $env:GIT_AUTHOR_EMAIL = $email
  $env:GIT_COMMITTER_NAME = $auth
  $env:GIT_COMMITTER_EMAIL = $email
  G commit -m $msgs[$i]
}

G checkout -b feature/graph
for ($i = 0; $i -lt 6; $i++) {
  Add-Content -Path "$dir\graph.txt" -Value "graph $i"
  G add -A
  G commit -m "Граф: шаг $($i + 1)"
}

G checkout -b feature/panels main
for ($i = 0; $i -lt 4; $i++) {
  Add-Content -Path "$dir\panels.txt" -Value "panel $i"
  G add -A
  G commit -m "Панели: шаг $($i + 1)"
}

G checkout main
G merge --no-ff feature/panels -m "Слияние панелей в основную ветку"
G merge --no-ff feature/graph -m "Слияние графа в основную ветку"
G tag -a v0.1 -m "Первый прототип"
Add-Content -Path "$dir\src.txt" -Value "hotfix prep"
G add -A
G commit -m "Подготовка к релизу"

G checkout -b hotfix/scroll
Add-Content -Path "$dir\scroll.txt" -Value "fix"
G add -A
G commit -m "Исправлен скролл колесом"
G checkout main
G merge --no-ff hotfix/scroll -m "Хотфикс скролла"
Add-Content -Path "$dir\src.txt" -Value "release"
G add -A
G commit -m "Релиз 1.0"
G tag v1.0

G checkout -b remote-sim
Add-Content -Path "$dir\remote.txt" -Value "remote"
G add -A
G commit -m "Коммит для удалённой ветки"
G update-ref refs/remotes/origin/remote-sim HEAD
G checkout main
G update-ref refs/remotes/origin/main HEAD

Write-Output "created: $dir"
git -C $dir log --oneline --all | Measure-Object | Select-Object -ExpandProperty Count
