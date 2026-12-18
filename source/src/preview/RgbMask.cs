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
var rgb=ColorSpace.DeviceRGB, overlay=null, marks=null, clips=[], found=false;
function mark(path,stroke,m) {
    // Same maximum stretch as Scale::max_scale in artwork.rs, without raster scaling.
    function norm(a,b){return Math.sqrt(a*a+b*b);}
    var stretch=(norm(m[0]+m[3],m[1]-m[2])+norm(m[0]-m[3],m[1]+m[2]))/2;
    if (!stretch || stroke.getLineWidth()*stretch/scale*25.4/72 >= 0.1-1e-7) return;
    if (!marks) {
        overlay=new Pixmap(rgb,pix.getBounds(),true);
        overlay.clear();
        marks=new DrawDevice([1,0,0,1,0,0],overlay);
        clips.forEach(function(c){marks[c.name].apply(marks,c.args);});
    }
    found=true;
    marks.strokePath(path,new StrokeState({lineWidth:12/stretch}),m,rgb,[1,1,1],0.85);
    marks.strokePath(path,new StrokeState({lineWidth:7/stretch}),m,rgb,[1,0.06,0.25],1);
}
function ink(cs) { return [cs && cs.isRGB() ? 1 : 0]; }
function paint(name,index) {
    device[name]=function() {
        var a=Array.prototype.slice.call(arguments);
        a[index+1]=ink(a[index]); a[index]=gray;
        draw[name].apply(draw,a);
        if (name=='strokePath') mark(a[0],a[1],a[2]);
    };
}
paint('fillPath',3); paint('strokePath',3); paint('fillText',2);
paint('strokeText',3); paint('fillImageMask',2);
['clipPath','clipStrokePath','clipText','clipStrokeText','clipImageMask','popClip'].forEach(function(name) {
    device[name]=function(){
        draw[name].apply(draw,arguments);
        if (marks) marks[name].apply(marks,arguments);
        else if (name=='popClip') clips.pop();
        else clips.push({name:name,args:Array.prototype.slice.call(arguments)});
    };
});
device.fillImage=function(img,m,alpha) {
    var path=new Path(); path.rect(0,0,1,1);
    draw.fillPath(path,false,m,gray,ink(img.getColorSpace()),alpha);
};
device.fillShade=function(shade,m,alpha){draw.fillShade(shade,m,alpha);};
page.run(device,[scale,0,0,scale,-b[0]*scale,-b[1]*scale]);
draw.close();
if (found) {marks.close();overlay.saveAsPNG(scriptArgs[3]+'.lines.png');}
pix.saveAsPNG(scriptArgs[3]);";

    readonly byte[] pixels;
    readonly int width,height;
    internal BitmapSource Lines { get; private set; }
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
        if (File.Exists(file+".lines.png")) {
            using (var stream = File.OpenRead(file+".lines.png")) {
                Lines = BitmapFrame.Create(stream,BitmapCreateOptions.None,BitmapCacheOption.OnLoad);
                Lines.Freeze();
            }
        }
    }

    public bool Contains(double x,double y)
    {
        return pixels[(int)(y*height)*width+(int)(x*width)] == 255;
    }

    public static RgbMask Read(string program,string file,int page,string layers,CancellationToken token)
    {
        var script = Path.Combine(Path.GetTempPath(),"TrimBox-"+Guid.NewGuid().ToString("N")+".js");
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
            File.Delete(output+".lines.png");
        }
    }
}
