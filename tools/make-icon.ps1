# Генерирует assets\easygit.ico (16..256 px) — тот же знак, что рисует приложение:
# скруглённый квадрат ACCENT с белым графом. Иконка нужна контекстному меню,
# потому что у exe нет встроенного ресурса.
#
# Запуск: powershell -NoProfile -ExecutionPolicy Bypass -File tools\make-icon.ps1

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$outDir = Join-Path $root "assets"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$outPath = Join-Path $outDir "easygit.ico"

function New-RoundedPath([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = [single]($r * 2)
    $path.AddArc($x, $y, $d, $d, [single]180, [single]90)
    $path.AddArc($x + $w - $d, $y, $d, $d, [single]270, [single]90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, [single]0, [single]90)
    $path.AddArc($x, $y + $h - $d, $d, $d, [single]90, [single]90)
    $path.CloseFigure()
    return $path
}

function New-IconFrame([int]$size) {
    $scale = $size / 32.0
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    # Скруглённый квадрат: в приложении это Rect(1,1,30,30), radius 8 при 32 px.
    $m = [single]([Math]::Max(0.5, 1.0 * $scale))
    $w = [single]($size - 2 * $m)
    $radius = [single](8.0 * $scale)
    $path = New-RoundedPath $m $m $w $w $radius
    $brush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 91, 157, 255))
    $g.FillPath($brush, $path)

    # Граф: узлы (10,10), (10,22), (21,16) — как в main.rs.
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::White, [single]([Math]::Max(1.1, 2.4 * $scale)))
    $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round

    $x1 = [single](10.0 * $scale)
    $y1 = [single](10.0 * $scale)
    $x2 = [single](10.0 * $scale)
    $y2 = [single](22.0 * $scale)
    $x3 = [single](21.0 * $scale)
    $y3 = [single](16.0 * $scale)

    $g.DrawLine($pen, $x1, $y1, $x2, $y2)
    $g.DrawLine($pen, $x1, $y1, $x3, $y3)

    $nodeBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
    $nr = [single](2.7 * $scale)
    foreach ($p in @(@($x1, $y1), @($x2, $y2), @($x3, $y3))) {
        $g.FillEllipse($nodeBrush, [single]($p[0] - $nr), [single]($p[1] - $nr), [single]($nr * 2), [single]($nr * 2))
    }
    $g.Dispose()

    # Классический DIB-кадр (BGRA + AND-маска), а не PNG: так ICO понимают
    # и проводник, и старые API вроде System.Drawing.Icon.
    $rect = New-Object System.Drawing.Rectangle(0, 0, $size, $size)
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $stride = $data.Stride
    $pixels = New-Object byte[] ($stride * $size)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $pixels, 0, $pixels.Length)
    $bmp.UnlockBits($data)
    $bmp.Dispose()

    $maskRow = [int][Math]::Ceiling($size / 8.0)
    $maskRow = ($maskRow + 3) -band (-bnot 3)
    $mask = New-Object byte[] ($maskRow * $size)
    for ($y = 0; $y -lt $size; $y++) {
        $srcRow = $size - 1 - $y   # DIB хранит строки снизу вверх
        for ($x = 0; $x -lt $size; $x++) {
            $alpha = $pixels[$srcRow * $stride + $x * 4 + 3]
            if ($alpha -eq 0) {
                $mask[$y * $maskRow + [int][Math]::Floor($x / 8)] = $mask[$y * $maskRow + [int][Math]::Floor($x / 8)] -bor (0x80 -shr ($x % 8))
            }
        }
    }

    $ms = New-Object System.IO.MemoryStream
    $bw = New-Object System.IO.BinaryWriter($ms)
    $bw.Write([uint32]40)             # biSize
    $bw.Write([int32]$size)           # biWidth
    $bw.Write([int32]($size * 2))     # biHeight: XOR + AND
    $bw.Write([uint16]1)              # biPlanes
    $bw.Write([uint16]32)             # biBitCount
    $bw.Write([uint32]0)              # biCompression
    $bw.Write([uint32]($size * $size * 4))
    $bw.Write([int32]0)
    $bw.Write([int32]0)
    $bw.Write([uint32]0)
    $bw.Write([uint32]0)
    for ($y = $size - 1; $y -ge 0; $y--) {
        $bw.Write($pixels, $y * $stride, $size * 4)
    }
    $bw.Write($mask)
    $bw.Flush()
    return ,$ms.ToArray()
}

$sizes = @(16, 20, 24, 32, 40, 48, 64, 96, 128)
$frames = @()
foreach ($s in $sizes) {
    $frames += ,(New-IconFrame $s)
}

$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($out)
$bw.Write([uint16]0)              # reserved
$bw.Write([uint16]1)              # type: icon
$bw.Write([uint16]$sizes.Count)   # image count

$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]
    $dim = if ($s -ge 256) { 0 } else { $s }
    $bw.Write([byte]$dim)         # width (0 = 256)
    $bw.Write([byte]$dim)         # height
    $bw.Write([byte]0)            # palette colors
    $bw.Write([byte]0)            # reserved
    $bw.Write([uint16]1)          # color planes
    $bw.Write([uint16]32)         # bits per pixel
    $bw.Write([uint32]$frames[$i].Length)
    $bw.Write([uint32]$offset)
    $offset += $frames[$i].Length
}
foreach ($f in $frames) {
    $bw.Write($f)
}
$bw.Flush()
[System.IO.File]::WriteAllBytes($outPath, $out.ToArray())

Write-Host "icon: $outPath ($((Get-Item $outPath).Length) bytes, $($sizes.Count) sizes)"
