param([string]$Folder = "$PSScriptRoot\..\source\target\outline-tools\engine")
$ErrorActionPreference = 'Stop'
$dest = Join-Path $env:LOCALAPPDATA 'Iksap\Ghostscript\10.08.1'
$null = New-Item -ItemType Directory -Force $dest
$hashes = @{
    'bin\gswin64c.exe' = '88DAECC0B6477CF9695C80D2247854A18D8852032AC78B4C9038B45968C76D5F'
    'bin\gsdll64.dll' = '5E9C29DF83628ED199A8FD9D69BAEB89EED8CC793C6D0EABABB89B8B2DFD1E52'
    'doc\COPYING' = '57C8FF33C9C0CFC3EF00E650A1CC910D7EE479A8BC509F6C9209A7C2A11399D6'
}
foreach ($key in $hashes.Keys) {
    $src = (Resolve-Path -LiteralPath (Join-Path $Folder $key)).Path
    $out = Join-Path $dest (Split-Path $key -Leaf)
    if ((Get-FileHash $src).Hash -ne $hashes[$key]) { throw "Unexpected checksum for $src" }
    if (!(Test-Path -LiteralPath $out)) { [IO.File]::Copy($src,$out,$false) }
    if ((Get-FileHash $out).Hash -ne $hashes[$key]) { throw "Unexpected checksum for $out" }
}
