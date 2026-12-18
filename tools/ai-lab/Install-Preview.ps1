# Windows x64, VectorCraft CLI 0.26.0. No GUI or shell extensions.
param([string]$Cli = "$PSScriptRoot\..\..\source\target\ai-lab\vectorcraft-cli.exe")
$ErrorActionPreference = 'Stop'
$hash = '251832107D423D7A1E3717E429C278107EBCB9204DB0BC1C526C28FA1217B283'
if ((Get-FileHash -LiteralPath $Cli).Hash -ne $hash) { throw 'Unexpected VectorCraft CLI checksum' }
$dir = Join-Path $env:LOCALAPPDATA 'TrimBox\VectorCraft\0.26.0'
$null = New-Item -ItemType Directory -Path $dir -Force
$target = Join-Path $dir 'vectorcraft-cli.exe'
if (!(Test-Path -LiteralPath $target)) {
    [IO.File]::Copy((Resolve-Path -LiteralPath $Cli).Path, $target, $false)
}
if ((Get-FileHash -LiteralPath $target).Hash -ne $hash) { throw 'Unexpected existing CLI file' }
Write-Output $target
