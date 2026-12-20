# Windows PowerShell 5.1. Test only, independent of Iksap and Adobe executables.
param(
    [string]$Illustrator = 'C:\Program Files\Adobe\Adobe Illustrator 2025',
    [string]$Lab = "$PSScriptRoot\..\..\source\target\ai-lab"
)
$ErrorActionPreference = 'Stop'
$vc = @("$Lab\vectorcraft-cli.exe", "$env:LOCALAPPDATA\Iksap\VectorCraft\0.26.0\vectorcraft-cli.exe",
    "$env:LOCALAPPDATA\TrimBox\VectorCraft\0.26.0\vectorcraft-cli.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$vc) { throw 'Install VectorCraft 0.26.0 first' }
$null = New-Item -ItemType Directory -Force -Path $Lab
if ((Get-FileHash -LiteralPath $vc).Hash -ne '251832107D423D7A1E3717E429C278107EBCB9204DB0BC1C526C28FA1217B283') {
    throw 'Expected the Windows x64 portable CLI from VectorCraft 0.26.0'
}
$dir = New-Item -ItemType Directory -Path (Join-Path $Lab ('run-' + [guid]::NewGuid().ToString('N')))
$utf8 = [Text.UTF8Encoding]::new($false)
$arrow = "$Illustrator\Support Files\Required\Resources\en_GB\Arrowheads.ai"
$templates = "$Illustrator\Cool Extras\en_GB\Templates\Blank Templates"
$box = "$templates\Boxes.ait"
$multi = "$Illustrator\Support Files\Required\UXP\extensions\com.adobe.illustrator.videoplayer\shapes\Combine_artwork.ait"
$mock = "$Illustrator\Support Files\Contents\Windows\Mockup-Default-Art\MockupDefaultArt.ai"
$inputs = @($arrow,$multi,$mock) + (Get-ChildItem -LiteralPath $templates -Filter '*.ait' -File).FullName
$before = Get-FileHash -LiteralPath $inputs

function Invoke-VectorTest($Name, $Steps) {
    $cmd = Join-Path $dir.FullName "$Name.json"
    [IO.File]::WriteAllText($cmd,(ConvertTo-Json -InputObject @($Steps) -Depth 8 -Compress),$utf8)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $lines = & $vc --safe-mode run --commands $cmd
    $clock.Stop()
    if ($LASTEXITCODE -ne 0) { throw "VectorCraft failed on $Name" }
    $lines | Set-Content -LiteralPath "$Name.log" -Encoding UTF8
    Write-Host "$Name $($clock.ElapsedMilliseconds) ms"
    $lines | ForEach-Object { ($_ | ConvertFrom-Json).result }
}

function Open-Sample($Path, $Native = 'always') {
    @{command='document.open';params=@{path=$Path;editingData=$Native}}
}
function Read-Layers {
    @{command='document.inspect';params=@{kind='Layer'}}
}
function Set-Visibility($Id, $Show) {
    @{command='layer.setProps';params=@{id=$Id;visible=$Show}}
}
function Export-Board($Path, $Index, $Scale) {
    @{command='document.export';params=@{path=$Path;artboard=$Index;scale=$Scale;background='white'}}
}
function Assert-Lab($Ok, $Reason) {
    if (!$Ok) {throw $Reason}
}
function Compare-Frames($Left, $Right, $Same) {
    $equal = (Get-FileHash -LiteralPath $Left).Hash -eq (Get-FileHash -LiteralPath $Right).Hash
    Assert-Lab ($equal -eq $Same) "Unexpected comparison $Left / $Right"
}

# Test fixtures only. One blank PDF page and the original private streams, no preview.
function New-PrivateFixture([string]$Source, [string]$OutFile) {
    $latin = [Text.Encoding]::GetEncoding(28591)
    $raw = $latin.GetString([IO.File]::ReadAllBytes($Source))
    $refs = [regex]::Matches($raw,'/AIPrivateData(\d+)\s+(\d+)\s+0\s+R\b')
    if (!$refs.Count) {throw 'No private data'}
    $objects = @(
        '<< /Type /Catalog /Pages 2 0 R >>'
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>'
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 320 210] /Resources << >> /Contents 4 0 R /PieceInfo << /Illustrator 5 0 R >> >>'
        ("<< /Length 0 >>"+[char]10+"stream"+[char]10+[char]10+"endstream")
        '<< /Private 6 0 R /LastModified (D:20260101000000Z) >>'
        ''
    )
    $dict = '<< /ContainerVersion 12 /CreatorVersion 27 /RoundtripStreamType 2 /RoundtripVersion 24 /NumBlock ' + $refs.Count
    foreach ($ref in $refs) {
        $n = [int]$ref.Groups[1].Value
        $id = $ref.Groups[2].Value
        if ($n -ne $objects.Count-5) {throw 'Unexpected block order'}
        $match = [regex]::Match($raw,"(?:^|[\r\n])$id 0 obj\s*<<\s*/Length\s+(\d+)\s*>>\s*stream(?:\r\n|\n|\r)")
        if (!$match.Success) {throw "Unexpected private stream $id"}
        $len = [int]$match.Groups[1].Value
        $data = $raw.Substring($match.Index+$match.Length,$len)
        $dict += " /AIPrivateData$n "+($n+6)+" 0 R"
        $objects += "<< /Length $len >>"+[char]10+"stream"+[char]10+$data+[char]10+"endstream"
    }
    $objects[5] = $dict + ' >>'
    $pdf = [Text.StringBuilder]::new("%PDF-1.6"+[char]10)
    $count = $objects.Count+1
    $xref = "xref"+[char]10+"0 $count"+[char]10+"0000000000 65535 f "+[char]10
    $i=1
    foreach ($obj in $objects) {
        $xref += $pdf.Length.ToString('0000000000')+" 00000 n "+[char]10
        $null = $pdf.Append("$i 0 obj"+[char]10+$obj+[char]10+"endobj"+[char]10)
        $i++
    }
    $pos=$pdf.Length
    $null=$pdf.Append($xref+"trailer << /Size $count /Root 1 0 R >>"+[char]10+"startxref"+[char]10+$pos+[char]10+"%%EOF")
    [IO.File]::WriteAllBytes($OutFile,$latin.GetBytes($pdf.ToString()))
}

# Only for the known shipped templates. Change the Zstd window descriptor on
# disposable copies. Not a general fix for unknown or larger compressed streams.
function New-WindowSample([string]$Source,[string]$OutFile) {
    $b=[IO.File]::ReadAllBytes($Source)
    $d=[Text.Encoding]::ASCII.GetString($b)
    $i=$d.IndexOf('%AI24_ZStandard_Data',[StringComparison]::Ordinal)
    if ($i -lt 0 -or [BitConverter]::ToString($b,$i+20,6) -ne '28-B5-2F-FD-00-88') {throw 'Expected Illustrator 24 frame not found'}
    $b[$i+25]=0x58
    [IO.File]::WriteAllBytes($OutFile,$b)
}

$previousEncoding = [Console]::OutputEncoding
$previousPrefs = $env:VECTORCRAFT_NO_PREFS
Push-Location -LiteralPath $dir.FullName
try {
    [Console]::OutputEncoding = $utf8
    $env:VECTORCRAFT_NO_PREFS = '1'
    $create = Get-Content -LiteralPath "$PSScriptRoot\label.json" -Raw -Encoding utf8 | ConvertFrom-Json
    $null = Invoke-VectorTest 'create' $create
    New-PrivateFixture "$PWD\fixture.ai" "$PWD\label.ai"
    New-PrivateFixture $multi "$PWD\logos.ai"
    $control = Invoke-VectorTest 'control' @(
        Open-Sample 'label.ai' $false
        Read-Layers
        Open-Sample 'label.ai'
        Read-Layers
    )
    Assert-Lab ($control[1].artboards.Count -eq 1 -and $control[1].objects -eq 1) 'PDF control is not empty'
    $model = $control[-1]
    Assert-Lab (($model.artboards.name -join '/') -eq 'Front/Back') 'Artboards differ'
    $cut = $model.nodes | Where-Object name -eq 'Cut'
    $text = $model.nodes | Where-Object name -eq 'Text'
    Assert-Lab ($cut -and !$cut.visible -and $text.visible -and $model.nodes.Count -eq 3) 'Incorrect initial visibility'
    $null = Invoke-VectorTest 'label' @(
        Open-Sample 'label.ai'
        foreach ($i in 0,1) {Export-Board "label-$i-0.png" $i 3}
        Set-Visibility $cut.id $true
        foreach ($i in 0,1) {Export-Board "label-$i-1.png" $i 3}
        Set-Visibility $text.id $false
        foreach ($i in 0,1) {Export-Board "label-$i-3.png" $i 3}
        Set-Visibility $cut.id $false
        foreach ($i in 0,1) {Export-Board "label-$i-2.png" $i 3}
        Set-Visibility $text.id $true
        Export-Board 'restored.png' 0 3
        Export-Board 'zoom.png' 0 6
        @{command='document.export';params=@{path='label.svg';format='svg'}}
    )
    foreach ($i in 0,1) {
        $hashes = Get-FileHash -Path "label-$i-*.png"
        Assert-Lab (($hashes.Hash | Select-Object -Unique).Count -eq 4) 'Layer outputs did not change'
    }
    Compare-Frames 'label-0-0.png' 'restored.png' $true
    Compare-Frames 'label-0-0.png' 'label-1-0.png' $false
    $svg = Get-Content -Raw -LiteralPath label.svg -Encoding utf8
    Assert-Lab ($svg.Contains('<text') -and $svg.Contains('<path') -and !$svg.Contains('<image')) 'Missing vector geometry'

    $logos = Invoke-VectorTest 'logos' @(
        Open-Sample 'logos.ai'
        Read-Layers
        foreach ($i in 0,1,2) {Export-Board "logo-$i.png" $i 1.6}
    )
    Assert-Lab ($logos[1].artboards.Count -eq 3) 'Missing private artboards'

    $source = Invoke-VectorTest 'original' @(
        Open-Sample $arrow
        Read-Layers
        Open-Sample $mock
        Read-Layers
        Export-Board 'mock.png' 0 5
    )
    $header = $source[1].nodes | Where-Object name -eq 'Layer 5'
    Assert-Lab ($source[1].nodes.Count -eq 5 -and $header) 'Missing original layers'
    $null = Invoke-VectorTest 'arrows' @(
        Open-Sample $arrow
        Export-Board 'arrows-on.png' 0 1.5
        Set-Visibility $header.id $false
        Export-Board 'arrows-off.png' 0 1.5
        Set-Visibility $header.id $true
        Export-Board 'arrows-reset.png' 0 1.5
    )
    Compare-Frames 'arrows-on.png' 'arrows-off.png' $false
    Compare-Frames 'arrows-on.png' 'arrows-reset.png' $true
    $table = foreach ($f in Get-ChildItem -LiteralPath $templates -File -Filter '*.ait') {
        $copy = "$PWD\$($f.Name)"
        New-WindowSample $f.FullName $copy
        $result = Invoke-VectorTest $f.BaseName @(
            Open-Sample $f.FullName
            Read-Layers
            Open-Sample $copy
            Read-Layers
        )
        [pscustomobject]@{
            Template=$f.BaseName
            Before=$result[1].artboards.Count
            After=$result[3].artboards.Count
            Layers=$result[3].nodes.Count
            BeforeWarnings=$result[0].warnings -join ' / '
            AfterWarnings=$result[2].warnings -join ' / '
            Names=$result[3].artboards.name -join ' / '
        }
    }
    $table | Export-Csv -Encoding utf8 -NoTypeInformation -LiteralPath templates.csv
    $boxes = Invoke-VectorTest 'dieline' @(
        Open-Sample 'Boxes.ait'
        Read-Layers
    )
    $die = $boxes[1].nodes | Where-Object name -eq 'die line'
    Assert-Lab ($die -and $boxes[1].artboards.Count -eq 3) 'Missing packaging layer'
    $null = Invoke-VectorTest 'packaging' @(
        Open-Sample 'Boxes.ait'
        foreach ($i in 0,1,2) {Export-Board "box-$i-on.png" $i 0.65}
        Set-Visibility $die.id $false
        foreach ($i in 0,1,2) {Export-Board "box-$i-off.png" $i 0.65}
        Set-Visibility $die.id $true
        Export-Board 'box-reset.png' 0 0.65
    )
    foreach ($i in 0,1,2) {Compare-Frames "box-$i-on.png" "box-$i-off.png" $false}
    Compare-Frames 'box-0-on.png' 'box-reset.png' $true
    Add-Type -AssemblyName System.Drawing
    $normal = [Drawing.Bitmap]::new("$PWD\restored.png")
    $zoom = [Drawing.Bitmap]::new("$PWD\zoom.png")
    try {
        Assert-Lab ($zoom.Width -eq 1920 -and $zoom.Width -eq 2*$normal.Width -and $zoom.Height -eq 2*$normal.Height) 'Scale error'
    } finally { $normal.Dispose(); $zoom.Dispose() }
    $after = Get-FileHash -LiteralPath $inputs
    Assert-Lab (!(Compare-Object $before $after -Property Path,Hash)) 'Source hash changed'
    Copy-Item -LiteralPath "$PSScriptRoot\report.html" -Destination $dir.FullName
    Write-Host "Verified $($after.Count) original hashes. Report directory $PWD"
} finally {
    Pop-Location
    [Console]::OutputEncoding = $previousEncoding
    $env:VECTORCRAFT_NO_PREFS = $previousPrefs
}
