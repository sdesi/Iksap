$ErrorActionPreference = 'Stop'
$assembly = [Reflection.Assembly]::LoadFrom($env:IKSAP_TEST_ASSEMBLY)
$render = $assembly.GetType("Render")
$render.GetField('Iksap','NonPublic,Static').SetValue($null,$env:IKSAP_TEST_PROGRAM)
$read = $render.GetMethod("Read")
$folder = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))).FullName
function Test-Preview($path, $width, $height, $page = 0, $count = 1) {
    $params = [object[]]@($path.PSObject.BaseObject, [int]$page, 0)
    $img = $read.Invoke($null, $params)
    if ($img.PixelWidth -ne $width -or $img.PixelHeight -ne $height -or $params[2] -ne $count) {
        throw "Unexpected size or page count for $path"
    }
}
try {
    Add-Type -AssemblyName System.Drawing
    $raster = $render.GetMethod('RasterInfo',[Reflection.BindingFlags]'Static,NonPublic')
    $bitmap = [Drawing.Bitmap]::new(72, 36)
    try {
        foreach ($format in 'Jpeg','Png','Gif','Tiff','Bmp') {
            $file = Join-Path $folder "Пример файла.$format"
            $bitmap.Save($file, [Drawing.Imaging.ImageFormat]::$format)
            Test-Preview $file 72 36
            $fields = $raster.Invoke($null, [object[]]@($file.PSObject.BaseObject)).Split([char]9)
            if ($fields[0] -ne '72' -or $fields[1] -ne '36') {throw "Wrong original image dimensions for $format"}
            if ($format -eq 'Tiff' -and $fields[3] -ne '1') {throw 'Expected flat TIFF'}
        }
    } finally { $bitmap.Dispose() }
    $export = $assembly.GetType("SmartPsd").GetMethod('Export',[Reflection.BindingFlags]'NonPublic,Static')
    $original = Join-Path $folder 'Пример файла.Png'
    $placed = Join-Path $folder 'Объект.psd'
    $call = New-Object 'object[]' 1
    $call[0] = [string[]]@('--smart','0',$original,$placed)
    $null = $export.Invoke($null,$call)
    Test-Preview $placed 72 36
    # RLE composite with no thumbnail, produced independently of Iksap.
    $layered = Join-Path $folder 'Layers.PSD'
    [IO.File]::Copy((Resolve-Path 'tests/layers.psd.fixture').Path,$layered)
    Test-Preview $layered 60 40
    $binary = [Text.Encoding]::GetEncoding(28591)
    $psd = $binary.GetString([IO.File]::ReadAllBytes($placed))
    foreach ($record in '8BPS','8BIMSoLd','8BIMlnk2','liFD',$binary.GetString([IO.File]::ReadAllBytes($original))) {
        if (!$psd.Contains($record)) { throw 'Missing embedded smart object data' }
    }
    $layers = $assembly.GetType('TiffLayers').GetMethod('Count',[Reflection.BindingFlags]'Static,NonPublic')
    foreach ($pair in @('8BIMLayr','MIB861rL','MIB823rL')) {
        $data = [IO.MemoryStream]::new()
        $writer = [IO.BinaryWriter]::new($data)
        try {
            # One little-endian IFD entry, with a negative layer count for merged alpha.
            $writer.Write([byte[]]@(73,73,42,0,8,0,0,0,1,0,92,147,7,0,52,0,0,0,26,0,0,0,0,0,0,0))
            $writer.Write([Text.Encoding]::ASCII.GetBytes('Adobe Photoshop Document Data Block' + [char]0 + $pair))
            if ($pair.StartsWith('8BIM')) { $writer.Write([byte[]]@(0,0,0,2,255,253,0,0)) }
            else { $writer.Write([byte[]]@(2,0,0,0,253,255,0,0)) }
            if ($layers.Invoke($null,[object[]]@($data)) -ne '3') {throw "Wrong layer count for $pair"}
            $data.SetLength(48)
            if ($layers.Invoke($null,[object[]]@($data)) -ne '') {throw 'Invalid layer tag must stay unknown'}
        } finally { $writer.Dispose() }
    }
    $jpeg = [Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $folder 'Пример файла.Jpeg')))
    $ai = Join-Path $folder 'Без PDF.ai'
    $packet = "<x:xmpmeta xmlns:x='adobe:ns:meta/' xmlns:ps='http://ns.adobe.com/photoshop/1.0/' ps:ICCProfile='Coated Test'><CreatorTool>Adobe Illustrator</CreatorTool><Thumbnails><image>$jpeg</image></Thumbnails></x:xmpmeta>"
    [IO.File]::WriteAllText($ai, $packet)
    Test-Preview $ai 72 36
    $profile = $render.GetMethod('DocumentProfile',[Reflection.BindingFlags]'NonPublic,Static')
    if ($profile.Invoke($null, [object[]]@($ai.PSObject.BaseObject,$false)) -ne 'Coated Test') {throw 'Document ICC missing'}
    $indd = Join-Path $folder 'Вёрстка.indd'
    [IO.File]::WriteAllText($indd, $packet)
    try {
        $null = $read.Invoke($null, [object[]]@($indd.PSObject.BaseObject,0,0))
        throw 'An embedded illustration was used instead of the document'
    } catch {
        if ($_.Exception.GetBaseException().GetType().Name -ne 'NoPreview') { throw }
    }
    $layout = "<x:xmpmeta xmlns:x='adobe:ns:meta/'><format>application/x-indesign</format><PageInfo><image>$jpeg</image><image>$jpeg</image></PageInfo></x:xmpmeta>"
    [IO.File]::AppendAllText($indd, $layout)
    Test-Preview $indd 72 36 1 2
    if ($profile.Invoke($null, [object[]]@($indd.PSObject.BaseObject,$true))) {throw 'Placed AI profile reported as INDD profile'}
    $pdf = (Resolve-Path 'tests/print.pdf').Path
    # Тот же дочерний процесс и UTF-8, что и у значков в Проводнике.
    $session = [Activator]::CreateInstance($assembly.GetType('QuickCheck+ScanSession'),$true)
    $scan = $session.GetType().GetMethod('Scan',[Reflection.BindingFlags]'Instance,NonPublic')
    $copy = Join-Path $folder 'Проверка статуса.PDF'
    [IO.File]::Copy($pdf,$copy)
    $params = [object[]]@($copy.PSObject.BaseObject,200,[Threading.CancellationToken]::None)
    $result = $scan.Invoke($session,$params)
    if ($result.State -ne 3 -or !$result.Stamp -or $result.Note -notmatch 'Page 1 · Unembedded fonts' -or
        $result.Note -notmatch 'Min. PPI · 200') { throw 'Incorrect Explorer PDF status or tooltip' }
    $readChecks = $assembly.GetType('PdfChecks').GetMethod('Read',[Reflection.BindingFlags]'Static,NonPublic')
    $report = $readChecks.Invoke($null,$params)
    if ($report.Error -or $report.Level -ne $result.State -or $report.Pages.Count -ne 2 -or
        $report.Pages[0].Level -ne 3 -or $report.Pages[1].Level -ne 2 -or
        $report.Pages[0].Values.Count -ne 12 -or $report.Pages[0].SizeSource -ne 'TrimBox' -or
        $report.Pages[0].WidthMm -ne '90' -or $report.Pages[0].HeightMm -ne '50' -or
        [Math]::Abs($report.Pages[0].Boxes['TrimBox'].Width - 90/110) -gt 0.0001 -or
        [Math]::Abs($report.Pages[0].Boxes['BleedBox'].Height - 56/70) -gt 0.0001 -or
        $report.Pages[0].Values[2].Value -ne '150–300' -or $report.Pages[0].Values[2].Level -ne 2 -or
        $report.Pages[0].Values[5].Value -notmatch 'Helvetica' -or
        $report.Pages[1].WidthMm -ne '70' -or $report.Pages[1].HeightMm -ne '110' -or
        $report.Pages[1].SizeSource -ne 'MediaBox' -or $report.Pages[1].Boxes.ContainsKey('TrimBox') -or
        $report.Pages[1].Issues[0].Value -notmatch 'No TrimBox') { throw 'Incorrect PDF viewer report' }
    $params[1] = 150
    $atLimit = $readChecks.Invoke($null,$params)
    if ($atLimit.Pages[0].Values[2].Level -ne 0) { throw 'Viewer ignored PPI limit' }
    [IO.File]::WriteAllText($copy,'not a PDF')
    $invalid = $readChecks.Invoke($null,$params)
    if (!$invalid.Error -or $invalid.Pages.Count) { throw 'Broken PDF has a successful report' }
    $broken = $scan.Invoke($session,$params)
    if ($broken.State -ne 3 -or $broken.Note -notmatch 'PDF preflight failed' -or
        $broken.Stamp -eq $result.Stamp) { throw 'Invalid or stale Explorer PDF status' }
    Test-Preview $pdf 2400 1527 0 2
    $again = $scan.Invoke($session,[object[]]@($pdf,300,[Threading.CancellationToken]::None))
    if ($again.Note -notmatch 'Min. PPI · 300' -or $again.Note -notmatch 'Unembedded fonts') { throw 'Batch stopped after bad PDF' }
    $session.Dispose()
    Test-Preview $pdf 1527 2400 1 2
    # Две монтажные области и красный слой поверх зелёного фона.
    $content="0 1 0 rg 0 0 100 100 re f /OC /Red BDC 1 0 0 rg 0 0 100 100 re f EMC"
    $objects=@("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] /D << /BaseState /ON /ON [5 0 R] /Order [5 0 R] >> >> >>",
        "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Properties << /Red 5 0 R >> >> >>",
        ("<< /Length $($content.Length) >>"+[char]10+"stream"+[char]10+$content+[char]10+"endstream"),
        "<< /Type /OCG /Name (Red) >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Properties << /Red 5 0 R >> >> >>")
    $doc="%PDF-1.6"+[char]10
    $xref="xref"+[char]10+"0 7"+[char]10+"0000000000 65535 f "+[char]10
    $i=1
    foreach($obj in $objects){$xref+=$doc.Length.ToString('0000000000')+" 00000 n "+[char]10; $doc+="$i 0 obj"+[char]10+$obj+[char]10+"endobj"+[char]10;$i++}
    $pos=$doc.Length;$doc+=$xref+"trailer << /Size 7 /Root 1 0 R >>"+[char]10+"startxref"+[char]10+$pos+[char]10+"%%EOF"
    $file=Join-Path $folder 'Монтаж.ai'
    [IO.File]::WriteAllText($file,$doc,[Text.Encoding]::ASCII)
    $type = $assembly.GetType("PreviewSource")
    $src = [Activator]::CreateInstance($type,[object[]]@($file.PSObject.BaseObject))
    try {
        if ($src.Count -ne 2 -or $src.IsThumbnail -or $src.Layers[0] -ne 'Red' -or $src.Initial -ne '1') {
            throw 'Missing AI artboards or layer'
        }
        $pixel = New-Object byte[] 4
        foreach ($state in '0','1') {
            $img = $src.Page(0, 1.0, $state)
            $img.CopyPixels([Windows.Int32Rect]::new(1,1,1,1),$pixel,4,0)
            if ($pixel[2] -ne 255*[int]$state -or $pixel[1] -ne 255-$pixel[2]) { throw "Layer $state did not render" }
        }
        $img = $src.Page(1, 1.5, '1')
        if ($img.PixelWidth -ne 3600 -or $img.PixelHeight -ne 1800) { throw 'Incorrect zoom or page' }
    } finally { $src.Dispose() }
    if ([IO.File]::ReadAllText($file) -cne $doc) { throw 'Original file changed' }
    $inks = [int[]]::new(4)
    $mapType = $assembly.GetType('CmykMap')
    $sample = $mapType.GetMethod('Sample',[Reflection.BindingFlags]'NonPublic,Instance')
    $ctor = $mapType.GetConstructor('NonPublic,Instance',$null,[Type[]]@([IO.Stream]),$null)
    $header = [Text.Encoding]::ASCII.GetBytes(("P7","WIDTH 1","HEIGHT 1","DEPTH 4","MAXVAL 255","TUPLTYPE CMYK","ENDHDR","") -join [char]10)
    $stream = [IO.MemoryStream]::new([byte[]]($header + @(255,0,0,0)))
    $map = $ctor.Invoke([object[]]@($stream))
    $sample.Invoke($map,[object[]]@(0.999,0.999,$inks))
    if (($inks -join ',') -ne '100,0,0,0') { throw 'Incorrect CMYK channel order' }
    try {
        $null = $ctor.Invoke([object[]]@([IO.MemoryStream]::new($header)))
        throw 'Missing ink data accepted as a valid sample'
    } catch { if ($_.Exception.GetBaseException() -isnot [IO.EndOfStreamException]) { throw } }
    if ((Test-Path -LiteralPath "$env:LOCALAPPDATA\Iksap\MuPDF\1.28.5\mutool.exe") -or (Test-Path -LiteralPath "$env:LOCALAPPDATA\TrimBox\MuPDF\1.28.5\mutool.exe")) {
        $readMap = $mapType.GetMethod('Read',[Reflection.BindingFlags]'NonPublic,Static')
        $readSpots = $mapType.GetMethod('ReadSpots',[Reflection.BindingFlags]'NonPublic,Static')
        $highlight = $assembly.GetType("RgbMask").GetMethod('Highlight',[Reflection.BindingFlags]'NonPublic,Static')
        function Test-Highlight($path,$kind,$x,$y,$expected) {
            $img = $highlight.Invoke($null,[object[]]@($path.PSObject.BaseObject,0,'',$kind.PSObject.BaseObject,[uint32]300,'',[Threading.CancellationToken]::None))
            $img.CopyPixels([Windows.Int32Rect]::new(($x*$img.PixelWidth),($y*$img.PixelHeight),1,1),$pixel,4,0)
            if (($pixel[3] -gt 0) -ne $expected) { throw "Unexpected $kind highlight at $x, $y" }
        }
        Test-Highlight $pdf low 0.2 0.65 $false
        Test-Highlight $pdf low 0.6 0.65 $true
        $spotFile = Join-Path $folder 'spots.pdf'
        $paint = '/Ink cs .7 scn 0 0 50 100 re f 1 0 0 0 k 50 0 50 100 re f'
        $spotObjects = $objects.Clone()
        $spotObjects[2] = $objects[2].Replace('/Properties','/ColorSpace << /Ink [/Separation /PANTONE#20186#20C /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 .6 0] /N 1 >>] >> /Properties')
        $spotObjects[3] = $objects[3].Replace($content,$paint.PadRight($content.Length))
        $spotDoc="%PDF-1.6"+[char]10
        $offsets="xref"+[char]10+"0 7"+[char]10+"0000000000 65535 f "+[char]10
        $i=1
        foreach($obj in $spotObjects){$offsets+=$spotDoc.Length.ToString('0000000000')+" 00000 n "+[char]10; $spotDoc+="$i 0 obj"+[char]10+$obj+[char]10+"endobj"+[char]10;$i++}
        $spotDoc+=$offsets+"trailer << /Size 7 /Root 1 0 R >>"+[char]10+"startxref"+[char]10+$spotDoc.Length+[char]10+"%%EOF"
        [IO.File]::WriteAllText($spotFile,$spotDoc,[Text.Encoding]::ASCII)
        Test-Highlight $spotFile spot 0.25 0.5 $true
        Test-Highlight $spotFile spot 0.75 0.5 $false
        $map=$readSpots.Invoke($null,[object[]]@($spotFile.PSObject.BaseObject,0,'1',[Threading.CancellationToken]::None))
        $names=$mapType.GetField('names','NonPublic,Instance').GetValue($map)
        $plates=$mapType.GetField('plates','NonPublic,Instance').GetValue($map)
        if ($names.Length -ne 1 -or [Text.Encoding]::UTF8.GetString($names[0]) -ne 'PANTONE 186 C' -or
            [Math]::Abs($plates[0][600]-178) -gt 1 -or $plates[0][1800] -ne 0) {throw 'Incorrect spot channel or tint'}
        $sample.Invoke($map,[object[]]@(0.25,0.5,$inks))
        if (($inks -join ',') -ne '0,0,0,0') { throw 'Spot counted twice in CMYK' }
        $sample.Invoke($map,[object[]]@(0.75,0.5,$inks))
        if (($inks -join ',') -ne '100,0,0,0') { throw 'Incorrect process plates near spot' }
        [IO.File]::Delete($spotFile)
        $mixed = Join-Path $folder 'mixed.pdf'
        $blocks = '1 0 0 rg 0 0 50 100 re f 0 0 0 1 k 50 0 50 100 re f'
        [IO.File]::WriteAllText($mixed,$doc.Replace($content,$blocks.PadRight($content.Length)),[Text.Encoding]::ASCII)
        $map = $readMap.Invoke($null,[object[]]@($mixed.PSObject.BaseObject,0,'1',[Threading.CancellationToken]::None))
        $mask = $mapType.GetField('Rgb','NonPublic,Instance').GetValue($map)
        if (!$mask.Contains(0.25,0.5) -or $mask.Contains(0.75,0.5)) { throw 'Incorrect mixed PDF color mode' }
        [IO.File]::Delete($mixed)
        $strokes = '0 w 0 80 m 99 80 l S .283465 w 0 20 m 99 20 l S'
        [IO.File]::WriteAllText($mixed,$doc.Replace($content,$strokes.PadRight($content.Length)),[Text.Encoding]::ASCII)
        Test-Highlight $mixed thin 0.5 0.2 $true
        Test-Highlight $mixed thin 0.5 0.8 $false
        [IO.File]::Delete($mixed)
        # Preserve stream length and xref offsets in the layered fixture.
        $cmyk = Join-Path $folder 'inks.pdf'
        $patches = '0 0 0 1 k 0 0 90 90 re f/OC /Red BDC .6 .4 .4 1 k 0 0 90 90 re f EMC'
        if ($patches.Length -gt $content.Length) { throw 'Fixture too long' }
        [IO.File]::WriteAllText($cmyk,$doc.Replace($content,$patches.PadRight($content.Length)),[Text.Encoding]::ASCII)
        foreach ($test in @(@(0,'0',0.5,'0,0,0,100'),@(0,'1',0.5,'60,40,40,100'),@(1,'1',0.75,'0,0,0,0'))) {
            $map = $readMap.Invoke($null,[object[]]@($cmyk.PSObject.BaseObject,$test[0],$test[1],[Threading.CancellationToken]::None))
            $sample.Invoke($map,[object[]]@($test[2],0.5,$inks))
            if (($inks -join ',') -ne $test[3]) { throw "Incorrect CMYK sample $inks" }
        }
        [IO.File]::Delete($cmyk)
    }
    $list = [Activator]::CreateInstance($assembly.GetType("Explorer+Listing"),[object[]]@($file.PSObject.BaseObject))
    try {
        if ($list.Move(-1) -ne $indd -or $list.Move(1) -ne $file) { throw 'File navigation failed' }
    } finally { $list.Dispose() }
    # Этикетка из tools/ai-lab содержит только AIPrivateData и пустую страницу PDF.
    if ($env:IKSAP_TEST_AI) {
        $label = Join-Path $folder 'Этикетка 1.ai'
        [IO.File]::Copy($env:IKSAP_TEST_AI, $label)
        $before = (Get-FileHash -LiteralPath $label).Hash
        $src = [Activator]::CreateInstance($type,[object[]]@($label.PSObject.BaseObject))
        try {
            if (!$src.Native -or $src.IsPdf -or $src.CanSwitch -or $src.Count -ne 2 -or
                $src.Initial -ne '011' -or $src.Layers[0] -ne 'Cut' -or $src.BoardName(1) -ne 'Back') {
                throw 'Private artboards or initial AI layers missing'
            }
            $pixels = foreach ($state in '011','111','011') {
                $img = $src.Page(0, 1.0, $state)
                $img.CopyPixels([Windows.Int32Rect]::new(150,600,1,1),$pixel,4,0)
                $pixel -join ','
            }
            if ($pixels[0] -eq $pixels[1] -or $pixels[0] -ne $pixels[2]) { throw 'AI visibility did not round-trip' }
            $img = $src.Page(1,1.5,'011')
            if ($img.PixelWidth -ne 3600) { throw 'AI zoom failed' }
        } finally { $src.Dispose() }
        if ((Get-FileHash -LiteralPath $label).Hash -ne $before) { throw 'AI file changed' }
    }
    # Штатный пятистраничный образец InDesign 2025 без доступа к его миниатюрам.
    if ($env:IKSAP_TEST_INDD) {
        $book = Join-Path $folder 'Без миниатюр.indd'
        $latin = [Text.Encoding]::GetEncoding(28591)
        $data = $latin.GetString([IO.File]::ReadAllBytes($env:IKSAP_TEST_INDD))
        $data = $data.Replace('PageInfo','TestInfo').Replace('Thumbnails','TestImages')
        [IO.File]::WriteAllBytes($book, $latin.GetBytes($data))
        $before = (Get-FileHash -LiteralPath $book).Hash
        $thumb = $render.GetMethod('Thumbnail',[Reflection.BindingFlags]'NonPublic,Static')
        if ($thumb.Invoke($null, [object[]]@($book.PSObject.BaseObject,$true,0,0))) { throw 'XMP still readable' }
        $src = [Activator]::CreateInstance($type,[object[]]@($book.PSObject.BaseObject))
        try {
            if (!$src.Native -or !$src.IsLayout -or $src.IsThumbnail -or $src.Count -ne 5 -or
                $src.Layers[0] -ne 'Layer 1' -or $src.Initial -ne '1') { throw 'INDD structure missing' }
            $pixels = foreach ($state in '1','0','1') {
                $img = $src.Page(0,1.0,$state)
                $img.CopyPixels([Windows.Int32Rect]::new(480,600,1,1),$pixel,4,0)
                $pixel -join ','
            }
            if ($pixels[0] -eq $pixels[1] -or $pixels[0] -ne $pixels[2]) { throw 'INDD visibility did not round-trip' }
            $img = $src.Page(4,1.5,'1')
            if ($img.PixelWidth -ne 3600 -or $img.PixelHeight -ne 2700) { throw 'INDD last page or zoom failed' }
        } finally { $src.Dispose() }
        if ((Get-FileHash -LiteralPath $book).Hash -ne $before) { throw 'INDD source changed' }
    }
    # The standalone viewer shares the Rust document pane. Its tray bridge must be idle initially.
    $preview = $assembly.GetType("Preview")
    if ($preview.GetMethod('CloseActive').Invoke($null,@())) { throw 'Unexpected active preview' }
    $svg = Join-Path $folder 'Рисунок 1.svg'
    [IO.File]::WriteAllText($svg, '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="100" height="50" fill="red"/></svg>')
    Test-Preview $svg 2400 1200
} finally {
    foreach ($item in [IO.Directory]::GetFiles($folder)) { [IO.File]::Delete($item) }
    [IO.Directory]::Delete($folder)
}
