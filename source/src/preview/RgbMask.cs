using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Windows.Media;
using System.Windows.Media.Imaging;

// Replay the PDF paint order with white for RGB and black for other sources.
sealed class RgbMask
{
    const string Script = @"
var doc=Document.openDocument(scriptArgs[0]), layers=scriptArgs[2];
for(var i=0;i<layers.length;i++) doc.setLayerVisible(i,layers[i]=='1');
var page=doc.loadPage(+scriptArgs[1]), b=page.getBounds();
var w=b[2]-b[0], h=b[3]-b[1], scale=2400/Math.max(w,h);
var gray=ColorSpace.DeviceGray, pix=new Pixmap(gray,[0,0,Math.ceil(w*scale),Math.ceil(h*scale)],false);
pix.clear(0);
var draw=new DrawDevice([1,0,0,1,0,0],pix), device={};
function ink(cs) { return [cs && cs.isRGB() ? 1 : 0]; }
function paint(name,index) {
    device[name]=function() {
        var a=Array.prototype.slice.call(arguments);
        a[index+1]=ink(a[index]); a[index]=gray;
        draw[name].apply(draw,a);
    };
}
paint('fillPath',3); paint('strokePath',3); paint('fillText',2);
paint('strokeText',3); paint('fillImageMask',2);
['clipPath','clipStrokePath','clipText','clipStrokeText','clipImageMask','popClip'].forEach(function(name) {
    device[name]=function(){
        draw[name].apply(draw,arguments);
    };
});
device.fillImage=function(img,m,alpha) {
    var path=new Path(); path.rect(0,0,1,1);
    draw.fillPath(path,false,m,gray,ink(img.getColorSpace()),alpha);
};
device.fillShade=function(shade,m,alpha){draw.fillShade(shade,m,alpha);};
page.run(device,[scale,0,0,scale,-b[0]*scale,-b[1]*scale]);
draw.close();
pix.saveAsPNG(scriptArgs[3]);";

    readonly byte[] pixels;
    readonly int width,height;
    RgbMask(string file)
    {
        using (var stream = File.OpenRead(file)) {
            var frame = BitmapFrame.Create(stream,BitmapCreateOptions.None,BitmapCacheOption.OnLoad);
            var mask = new FormatConvertedBitmap(frame,PixelFormats.Gray8,null,0);
            width = mask.PixelWidth;
            height = mask.PixelHeight;
            pixels = new byte[width*height];
            mask.CopyPixels(pixels,width,0);
        }

    }

    internal void Write(BinaryWriter output)
    {
        output.Write(width);
        output.Write(height);
        output.Write(pixels);
    }

    public bool Contains(double x,double y)
    {
        return pixels[(int)(y*height)*width+(int)(x*width)] == 255;
    }

    internal static BitmapSource Highlight(string file,int page,string layers,string kind,uint value,string fonts,CancellationToken token)
    {
        var program = CraftEngine.ToolPath("MuPDF","1.28.5","mutool.exe");
        CraftEngine.CheckProgram(program,CmykMap.Digest);
        var script = Path.Combine(Path.GetTempPath(),"Iksap-"+Guid.NewGuid().ToString("N")+".js");
        var output = script+".png";
        try {
            using (var input = typeof(RgbMask).Assembly.GetManifestResourceStream("Highlight.js"))
            using (var stream = new FileStream(script,FileMode.CreateNew,FileAccess.Write))
            using (var reader = new StreamReader(input))
            using (var writer = new StreamWriter(stream)) {
                var json = new System.Web.Script.Serialization.JavaScriptSerializer();
                writer.WriteLine("var fonts="+json.Serialize(fonts.Split('\n'))+";");
                writer.Write(reader.ReadToEnd());
            }
            if (layers.Trim('0','1').Length != 0 || !System.Text.RegularExpressions.Regex.IsMatch(kind, "^[a-z]+$"))
                throw new InvalidDataException();
            var start = new ProcessStartInfo(program,"run \""+script+"\" \""+file+"\" "+page+
                " \""+layers+"\" \""+output+"\" "+kind+" "+value) {
                WorkingDirectory=Path.GetDirectoryName(program), UseShellExecute=false, CreateNoWindow=true
            };
            token.ThrowIfCancellationRequested();
            using (var process = Process.Start(start))
            using (token.Register(delegate {try { process.Kill(); } catch (Exception) {}})) {
                if (!process.WaitForExit(15000)) { process.Kill(); throw new TimeoutException(); }
                if (process.ExitCode != 0) throw new InvalidDataException();
            }
            using (var stream = File.OpenRead(output))
                return BitmapFrame.Create(stream,BitmapCreateOptions.None,BitmapCacheOption.OnLoad);
        } finally {
            File.Delete(script);
            File.Delete(output);
        }
    }

    public static RgbMask Read(string program,string file,int page,string layers,CancellationToken token)
    {
        var script = Path.Combine(Path.GetTempPath(),"Iksap-"+Guid.NewGuid().ToString("N")+".js");
        var output = script+".png";
        try {
            File.WriteAllText(script,Script);
            var start = new ProcessStartInfo(program,"run \""+script+"\" \""+file+"\" "+page+
                " \""+layers+"\" \""+output+"\"") {
                WorkingDirectory=Path.GetDirectoryName(program), UseShellExecute=false, CreateNoWindow=true
            };
            token.ThrowIfCancellationRequested();
            using (var process = Process.Start(start))
            using (token.Register(delegate { try { process.Kill(); } catch (Exception) {} })) {
                if (!process.WaitForExit(15000)) { process.Kill(); return null; }
                return process.ExitCode == 0 ? new RgbMask(output) : null;
            }
        } finally {
            File.Delete(script);
            File.Delete(output);
        }
    }
}
