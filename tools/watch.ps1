$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath (Join-Path $root 'source')
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\AppData\Local\TrimBox\tools\mingw64\bin;$env:Path"

# Вместо событий редактора проверяем файлы на диске, включая замену через переименование.
function Get-IksapInputs {
    $files = @(Get-ChildItem -LiteralPath 'src' -File -Recurse)
    $files += Get-Item -LiteralPath 'Cargo.toml', 'Cargo.lock', 'build.rs', '..\.cargo\config.toml' -ErrorAction SilentlyContinue
    ($files | Sort-Object FullName | ForEach-Object {
        "$($_.FullName)|$($_.LastWriteTimeUtc.Ticks)|$($_.Length)"
    }) -join "`n"
}

function Send-IksapSignal([System.Diagnostics.Process]$process, [string]$action) {
    $signal = $null
    if (![Threading.EventWaitHandle]::TryOpenExisting("Local\Iksap$action-$($process.Id)", [ref]$signal)) {
        return $false
    }
    try { return $signal.Set() } finally { $signal.Dispose() }
}

function Close-IksapWindow([System.Diagnostics.Process]$process) {
    $process.Refresh()
    if ($process.HasExited) { return $true }
    # В трее MainWindowHandle может указывать на служебное окно драйвера.
    if (!(Send-IksapSignal $process 'Close') -and !$process.CloseMainWindow()) { return $false }
    return $process.WaitForExit(5000)
}

# Windows блокирует запущенный exe. Отдельная копия оставляет Cargo свободный доступ к сборке.
$runDir = New-Item -ItemType Directory -Path 'target\watch' -Force
$exe = Join-Path $runDir.FullName 'Iksap.exe'
$previous = Get-Process -Name 'Iksap' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe } | Select-Object -First 1
try {
    $lock = [IO.File]::Open((Join-Path $runDir.FullName 'session.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch [IO.IOException] {
    if ($previous -and (Send-IksapSignal $previous 'Restore')) {
        Write-Host 'Вернул Iksap из трея. Автосборка уже работает.'
        return
    }
    Write-Host 'Автосборка уже работает в другом терминале.'
    return
}

$iksap = $null
$built = $null
$pending = Get-IksapInputs
try {
    Write-Host 'Автосборка включена. Для остановки выбери Exit в трее или нажми Ctrl+C в терминале.'
    while (!$iksap -or !$iksap.HasExited) {
        $inputs = Get-IksapInputs
        # Ждём два одинаковых снимка подряд, чтобы объединить серию сохранений.
        if ($inputs -eq $pending -and $inputs -ne $built) {
            $built = $inputs
            Write-Host 'Собираю Iksap...'
            cargo build --locked --bin Iksap
            if ($LASTEXITCODE -ne 0) {
                Write-Warning 'Сборка не удалась. Исправь ошибку и сохрани файл для повтора.'
            } elseif ($inputs -eq (Get-IksapInputs)) {
                if ($previous -and !$previous.HasExited) {
                    # Терминал предыдущей сессии закрылся, но его копия Iksap осталась.
                    if ((Get-FileHash -LiteralPath $exe).Hash -eq (Get-FileHash -LiteralPath 'target\debug\Iksap.exe').Hash) {
                        $iksap = $previous
                        $previous = $null
                        $null = Send-IksapSignal $iksap 'Restore'
                        Write-Host 'Подключился к уже работающей Iksap. Жду изменений...'
                        continue
                    }
                    if (!(Close-IksapWindow $previous)) {
                        Write-Warning 'Предыдущее окно Iksap занято. Закрой его и сохрани файл для повтора.'
                        continue
                    }
                    $previous.Dispose()
                }
                $previous = $null
                if ($iksap) {
                    if ($iksap.HasExited) { break }
                    if (!(Close-IksapWindow $iksap)) {
                        Write-Warning 'Не удалось закрыть окно. Закрой диалоги Iksap и сохрани файл ещё раз.'
                        continue
                    }
                    $iksap.Dispose()
                }
                Copy-Item -LiteralPath 'target\debug\Iksap.exe' -Destination $exe -Force
                $iksap = Start-Process -FilePath $exe -WorkingDirectory $PWD.Path -PassThru
                Write-Host 'Iksap запущена. Жду изменений...'
            }
        }
        $pending = $inputs
        Start-Sleep -Milliseconds 400
    }
} finally {
    if ($iksap -and !$iksap.HasExited) {
        $null = Close-IksapWindow $iksap
    }
    $lock.Dispose()
}
