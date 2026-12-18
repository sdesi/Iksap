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

function Send-StudioSignal([System.Diagnostics.Process]$process, [string]$action) {
    $signal = $null
    if (![Threading.EventWaitHandle]::TryOpenExisting("Local\TrimBox$action-$($process.Id)", [ref]$signal)) {
        return $false
    }
    try { return $signal.Set() } finally { $signal.Dispose() }
}

function Close-StudioWindow([System.Diagnostics.Process]$process) {
    $process.Refresh()
    if ($process.HasExited) { return $true }
    # В трее MainWindowHandle может указывать на служебное окно драйвера.
    if (!(Send-StudioSignal $process 'Close') -and !$process.CloseMainWindow()) { return $false }
    return $process.WaitForExit(5000)
}

# Windows блокирует запущенный exe. Отдельная копия оставляет Cargo свободный доступ к сборке.
$runDir = New-Item -ItemType Directory -Path 'target\watch' -Force
$exe = Join-Path $runDir.FullName 'TrimBox-Studio.exe'
$previous = Get-Process -Name 'TrimBox-Studio' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe } | Select-Object -First 1
try {
    $lock = [IO.File]::Open((Join-Path $runDir.FullName 'session.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch [IO.IOException] {
    if ($previous -and (Send-StudioSignal $previous 'Restore')) {
        Write-Host 'Вернул Studio из трея. Автосборка уже работает.'
        return
    }
    Write-Host 'Автосборка уже работает в другом терминале.'
    return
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
                if ($previous -and !$previous.HasExited) {
                    # Терминал предыдущей сессии закрылся, но его копия Studio осталась.
                    if ((Get-FileHash -LiteralPath $exe).Hash -eq (Get-FileHash -LiteralPath 'target\debug\TrimBox-Studio.exe').Hash) {
                        $studio = $previous
                        $previous = $null
                        $null = Send-StudioSignal $studio 'Restore'
                        Write-Host 'Подключился к уже работающей Studio. Жду изменений...'
                        continue
                    }
                    if (!(Close-StudioWindow $previous)) {
                        Write-Warning 'Предыдущее окно Studio занято. Закрой его и сохрани файл для повтора.'
                        continue
                    }
                    $previous.Dispose()
                }
                $previous = $null
                if ($studio) {
                    if ($studio.HasExited) { break }
                    if (!(Close-StudioWindow $studio)) {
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
        $null = Close-StudioWindow $studio
    }
    $lock.Dispose()
}
