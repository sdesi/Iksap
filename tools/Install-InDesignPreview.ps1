# Windows x64, DesignCraft CLI 0.22.0. No GUI or shell extensions.
param([string]$Cli = "$PSScriptRoot\..\source\target\indd-lab\designcraft-cli.exe")
$ErrorActionPreference = 'Stop'
$hash = '6AD7EB780351E3FEE36B12C2627BD6002F2E469E2F543019C1DE6164167BEE3B'
if ((Get-FileHash -LiteralPath $Cli).Hash -ne $hash) { throw 'Unexpected DesignCraft CLI checksum' }
$dir = Join-Path $env:LOCALAPPDATA 'TrimBox\DesignCraft\0.22.0'
$null = New-Item -ItemType Directory -Path $dir -Force
$target = Join-Path $dir 'designcraft-cli.exe'
if (!(Test-Path -LiteralPath $target)) {
    [IO.File]::Copy((Resolve-Path -LiteralPath $Cli).Path, $target, $false)
}
if ((Get-FileHash -LiteralPath $target).Hash -ne $hash) { throw 'Unexpected existing CLI file' }
Write-Output $target
