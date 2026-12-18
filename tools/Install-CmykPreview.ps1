# Extract mutool.exe and COPYING.txt from mupdf-1.28.5-windows.zip first.
param([string]$Folder = "$PSScriptRoot\..\source\target\cmyk-lab")
$ErrorActionPreference = 'Stop'
$hashes = @{
    'COPYING.txt' = '282751B8C98EE9E445346EB57A992C9ECBE25ED8DD554DF046777313E19B10F9'
    'mutool.exe' = '1FF045EEAB80A108A39760578001A547A31E8B663905F064088C4B2F82CBCF7F'
}
$dir = Join-Path $env:LOCALAPPDATA 'TrimBox\MuPDF\1.28.5'
$null = New-Item -ItemType Directory -Path $dir -Force
foreach ($name in 'COPYING.txt','mutool.exe') {
    $src = (Resolve-Path -LiteralPath (Join-Path $Folder $name)).Path
    $dst = Join-Path $dir $name
    if ((Get-FileHash -LiteralPath $src).Hash -ne $hashes[$name]) { throw "Unexpected checksum for $src" }
    if (!(Test-Path -LiteralPath $dst)) { [IO.File]::Copy($src, $dst, $false) }
    if ((Get-FileHash -LiteralPath $dst).Hash -ne $hashes[$name]) { throw "Unexpected checksum for $dst" }
}
Write-Output $dir
