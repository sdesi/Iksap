$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath (Join-Path $root 'source')
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\AppData\Local\TrimBox\tools\mingw64\bin;$env:Path"

# Вместо событий редактора проверяем файлы на диске, включая замену через переименование.
function Get-StudioInputs {
    $files = @(Get-ChildItem -LiteralPath 'src' -File -Recurse)
    $files += Get-Item -LiteralPath 'Cargo.toml', 'Cargo.lock', 'build.rs', '..\.cargo\config.toml' -ErrorAction SilentlyContinue
    ($files | Sort-Object FullName | ForEach-Object {
        "$($_.FullName)|$($_.LastWriteTimeUtc.Ticks)|$($_.Length)"
    }) -join "`n"
}

# Windows блокирует запущенный exe. Отдельная копия оставляет Cargo свободный доступ к сборке.
$runDir = New-Item -ItemType Directory -Path 'target\watch' -Force
$exe = Join-Path $runDir.FullName 'TrimBox-Studio.exe'
try {
    $lock = [IO.File]::Open((Join-Path $runDir.FullName 'session.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch [IO.IOException] {
    throw 'Режим разработки уже запущен или папка target\watch занята.'
}

$studio = $null
$built = $null
$pending = Get-StudioInputs
try {
    Write-Host 'Автосборка включена. Для остановки закрой окно Studio или нажми Ctrl+C в терминале.'
    while (!$studio -or !$studio.HasExited) {
        $inputs = Get-StudioInputs
        # Ждём два одинаковых снимка подряд, чтобы объединить серию сохранений.
        if ($inputs -eq $pending -and $inputs -ne $built) {
            $built = $inputs
            Write-Host 'Собираю TrimBox Studio...'
            cargo build --locked --bin TrimBox-Studio
            if ($LASTEXITCODE -ne 0) {
                Write-Warning 'Сборка не удалась. Исправь ошибку и сохрани файл для повтора.'
            } elseif ($inputs -eq (Get-StudioInputs)) {
                if ($studio) {
                    if ($studio.HasExited) { break }
                    $studio.Refresh()
                    if (!$studio.CloseMainWindow() -or !$studio.WaitForExit(5000)) {
                        Write-Warning 'Не удалось закрыть окно. Закрой диалоги Studio и сохрани файл ещё раз.'
                        continue
                    }
                    $studio.Dispose()
                }
                Copy-Item -LiteralPath 'target\debug\TrimBox-Studio.exe' -Destination $exe -Force
                $studio = Start-Process -FilePath $exe -WorkingDirectory $PWD.Path -PassThru
                Write-Host 'Studio запущена. Жду изменений...'
            }
        }
        $pending = $inputs
        Start-Sleep -Milliseconds 400
    }
} finally {
    if ($studio -and !$studio.HasExited) {
        $studio.Refresh()
        $null = $studio.CloseMainWindow()
    }
    $lock.Dispose()
}
