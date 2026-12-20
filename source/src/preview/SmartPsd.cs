using System;
using System.IO;
using System.Text;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;

// RGB PSD with one placed layer. The layer and composite contain rendered pixels.
// The document's lnk2/liFD record contains the original bytes, keyed by the SoLd ID.
sealed class SmartPsd
{
    readonly Stream output;
    readonly int w, h;
    readonly string id = Guid.NewGuid().ToString();
    readonly BitmapSource bitmap;

    SmartPsd(Stream target, BitmapSource source)
    {
        output = target;
        w = source.PixelWidth; h = source.PixelHeight;
        bitmap = source.Format == PixelFormats.Bgra32 ? source :
            new FormatConvertedBitmap(source, PixelFormats.Bgra32, null, 0);
    }

    static void CheckSize(int width, int height, long bytes)
    {
        if (width <= 0 || height <= 0 || width > 30000 || height > 30000 ||
            (long)width*height*8 + bytes > 2000000000)
            throw new InvalidDataException("Image exceeds PSD dimensions or file size");
    }

    internal static void Export(string[] args)
    {
        string file = args[2], target = args[3];
        using (var original = File.OpenRead(file)) {
            BitmapSource source;
            if (args.Length == 7) {
                int width = int.Parse(args[4]), height = int.Parse(args[5]), channels = int.Parse(args[6]);
                CheckSize(width,height,original.Length);
                if (channels != 3 && channels != 4) throw new InvalidDataException();
                byte[] pixels = new BinaryReader(Console.OpenStandardInput()).ReadBytes(checked(width*height*channels));
                if (pixels.Length != width*height*channels) throw new EndOfStreamException();
                if (channels == 4) {
                    for (int i=0;i<pixels.Length;i+=4) {
                        byte b = pixels[i]; pixels[i] = pixels[i+2]; pixels[i+2] = b;
                    }
                }
                source = BitmapSource.Create(width,height,96,96,channels == 4 ? PixelFormats.Bgra32 : PixelFormats.Rgb24,
                    null,pixels,width*channels);
            } else {
                var meta = Render.RasterInfo(file).Split('\t');
                int width = int.Parse(meta[0]), height = int.Parse(meta[1]);
                CheckSize(width,height,original.Length);
                var ext = Path.GetExtension(file).ToLowerInvariant();
                source = ext == ".psd" || ext == ".psb" ? Composite(original) : Render.Decode(original,30000);
                if (width != source.PixelWidth || height != source.PixelHeight)
                    throw new InvalidDataException("Full-resolution image unavailable");
            }
            original.Position = 0;
            using (var dest = new FileStream(target,FileMode.CreateNew,FileAccess.Write,FileShare.None,65536)) {
                try {
                    new SmartPsd(dest,source).Write(original,Path.GetFileName(file));
                    dest.Flush();
                } catch {
                    dest.Close();
                    File.Delete(target);
                    throw;
                }
            }
        }
    }

    void Byte(int n) { output.WriteByte((byte)n); }
    void Short(int n) { Byte(n>>8); Byte(n); }
    void Int(int n) { Short(n>>16); Short(n); }
    void Long(long n) { Int((int)(n>>32)); Int((int)n); }
    void Real(double n) { Long(BitConverter.DoubleToInt64Bits(n)); }
    void Tag(string s) { foreach (char c in s) Byte(c); }
    void Unicode(string s) { Int(s.Length+1); foreach (char c in s) Short(c); Short(0); }
    void Key(string s) { Int(s.Length==4 ? 0 : s.Length); Tag(s); }
    void Field(string name,string type) { Key(name); Tag(type); }
    void Integer(string name,int n) { Field(name,"long"); Int(n); }
    void Number(string name,double n) { Field(name,"doub"); Real(n); }
    void Unit(string name,string unit,double n) { Field(name,"UntF"); Tag(unit); Real(n); }
    void Descriptor(string type,int count) { Unicode(""); Key(type); Int(count); }
    void Block(string key,Action write)
    {
        Tag("8BIM"); Tag(key);
        Section(write,4);
    }
    void Section(Action write,int align)
    {
        long start = output.Position;
        Int(0); write();
        int size = checked((int)(output.Position-start-4));
        output.Position = start; Int(size); output.Position += size;
        while (size++ % align != 0) Byte(0);
    }
    void Warp()
    {
        Descriptor("warp",8);
        Field("warpStyle","enum"); Key("warpStyle"); Key("warpNone");
        Number("warpValue",0); Number("warpPerspective",0); Number("warpPerspectiveOther",0);
        Field("warpRotate","enum"); Key("Ornt"); Key("Hrzn");
        Field("bounds","Objc"); Descriptor("Rctn",4);
        Unit("Top ","#Pxl",0); Unit("Left","#Pxl",0); Unit("Btom","#Pxl",h); Unit("Rght","#Pxl",w);
        Integer("uOrder",4); Integer("vOrder",4);
    }
    void Placed()
    {
        int[] corners = {0,0,w,0,w,h,0,h};
        Block("PlLd",delegate {
            Tag("plcL"); Int(3); Byte(id.Length); Tag(id); Int(1); Int(1); Int(16); Int(2);
            foreach (int v in corners) Real(v);
            Int(0); Int(16); Warp();
        });
        Block("SoLd",delegate {
            Tag("soLD"); Int(4); Int(16); Descriptor("null",14);
            Field("Idnt","TEXT"); Unicode(id); Field("placed","TEXT"); Unicode(Guid.NewGuid().ToString());
            Integer("PgNm",1); Integer("totalPages",1);
            foreach (var name in new[]{"frameStep","duration"}) {
                Field(name,"Objc"); Descriptor("null",2);
                Integer("numerator",0); Integer("denominator",600);
            }
            Integer("frameCount",0); Integer("Annt",16); Integer("Type",2);
            foreach (var name in new[]{"Trnf","nonAffineTransform"}) {
                Field(name,"VlLs"); Int(8);
                foreach (int v in corners) { Tag("doub"); Real(v); }
            }
            Field("warp","Objc"); Warp();
            Field("Sz  ","Objc"); Descriptor("Pnt ",2); Number("Wdth",w); Number("Hght",h);
            Unit("Rslt","#Rsl",bitmap.DpiX);
        });
    }
    void Embedded(Stream original,string name)
    {
        Block("lnk2",delegate {
            long start = output.Position;
            Long(0); Tag("liFD"); Int(2); Byte(id.Length); Tag(id);
            Unicode(name);
            string ext = Path.GetExtension(name).ToLowerInvariant();
            Tag(ext==".psd" ? "8BPS" : ext==".psb" ? "8BPB" : ext==".png" ? "PNG " :
                ext==".jpg" || ext==".jpeg" ? "JPEG" : ext==".tif" || ext==".tiff" ? "TIFF" : "    ");
            Int(0); Long(original.Length); Byte(0);
            original.CopyTo(output);
            long size = output.Position-start-8;
            output.Position = start; Long(size); output.Position += size;
            while (size++ % 4 != 0) Byte(0);
        });
    }
    void Write(Stream original,string name)
    {
        Tag("8BPS"); Short(1); Int(0); Short(0); Short(4); Int(h); Int(w); Short(8); Short(3);
        Int(0);
        Section(delegate {
            Tag("8BIM"); Short(1005); Short(0); Int(16);
            foreach (var dpi in new[]{bitmap.DpiX,bitmap.DpiY}) {
                Int((int)(Math.Min(30000,dpi)*65536)); Short(1); Short(1);
            }
            double scale = Math.Min(1,768.0/Math.Max(w,h));
            var thumb = new TransformedBitmap(bitmap,new ScaleTransform(scale,scale));
            var encoder = new JpegBitmapEncoder { QualityLevel=90 };
            encoder.Frames.Add(BitmapFrame.Create(thumb));
            using (var jpg = new MemoryStream()) {
                encoder.Save(jpg);
                int stride = (thumb.PixelWidth*3+3)&~3;
                Tag("8BIM"); Short(1036); Short(0);
                Section(delegate {
                    Int(1); Int(thumb.PixelWidth); Int(thumb.PixelHeight); Int(stride);
                    Int(stride*thumb.PixelHeight); Int((int)jpg.Length); Short(24); Short(1);
                    jpg.WriteTo(output);
                },2);
            }
        },1);
        Section(delegate {
            Section(delegate {
                Short(-1); Int(0); Int(0); Int(h); Int(w); Short(4);
                for (int i=-1;i<3;i++) { Short(i); Int(w*h+2); }
                Tag("8BIMnorm"); Byte(255); Byte(0); Byte(8); Byte(0);
                Section(delegate {
                    Int(0); Int(0); Byte(5); Tag("Image"); Short(0);
                    Block("luni",delegate { Unicode(Path.GetFileNameWithoutExtension(name)); });
                    Block("lyid",delegate { Int(1); });
                    Placed();
                },1);
                foreach (int c in new[]{3,2,1,0}) { Short(0); Plane(c,false); }
            },2);
            Int(0);
            Embedded(original,name);
        },1);
        Short(0);
        foreach (int c in new[]{2,1,0,3}) Plane(c,true);
    }
    void Plane(int channel,bool composite)
    {
        byte[] buffer = new byte[4*w*Math.Min(h,64)], row = new byte[w];
        for (int y=0;y<h;y+=64) {
            int rows = Math.Min(64,h-y);
            bitmap.CopyPixels(new Int32Rect(0,y,w,rows),buffer,w*4,0);
            for (int j=0;j<rows;j++) {
                for (int x=0,i=j*w*4;x<w;x++,i+=4) {
                    int v = buffer[i+channel];
                    if (composite && channel!=3) v = 255-((255-v)*buffer[i+3]+127)/255;
                    row[x] = (byte)v;
                }
                output.Write(row,0,w);
            }
        }
    }

    // Read full-resolution merged pixels from PSD/PSB, never upscale the thumbnail.
    static int Read16(BinaryReader r) { return r.ReadByte()*256+r.ReadByte(); }
    static int Read32(BinaryReader r) { return checked(Read16(r)*65536+Read16(r)); }
    internal static BitmapSource Composite(Stream s, int maxEdge = 30000)
    {
        var r = new BinaryReader(s);
        if (Read32(r)!=0x38425053) throw new InvalidDataException();
        int version=Read16(r);
        if (version!=1 && version!=2) throw new InvalidDataException();
        bool big = version==2;
        s.Position=12;
        int channels=Read16(r), height=Read32(r), width=Read32(r), depth=Read16(r), mode=Read16(r);
        int planes = mode==3 ? 3 : mode==4 ? 4 : mode==1 ? 1 : 0;
        if (width<1 || height<1 || width>300000 || height>300000 || planes==0 || channels<planes || channels>64 || (depth!=8 && depth!=16))
            throw new InvalidDataException("Unsupported Photoshop color mode or depth");
        for (int i=0;i<2;i++) { int bytes=Read32(r); s.Position+=bytes; }
        if (big && Read32(r)!=0) throw new InvalidDataException();
        int layerBytes=Read32(r);
        long end=s.Position+layerBytes;
        bool alpha=false;
        if (layerBytes >= (big ? 10 : 6)) {
            if (big) Read32(r);
            if (Read32(r)>0) alpha=channels>planes && Read16(r)>32767;
        }
        s.Position=end;
        int compression=Read16(r);
        if (compression>1) throw new InvalidDataException("Unsupported Photoshop composite compression");
        if (compression==1) s.Position+=(big ? 4 : 2)*height*channels;
        int step=depth/8;
        double scale=Math.Min(1.0,(double)maxEdge/Math.Max(width,height));
        int w=Math.Max(1,(int)Math.Round(width*scale)), h=Math.Max(1,(int)Math.Round(height*scale));
        byte[] row=new byte[width*step], data=new byte[checked(w*h*4)];
        for (int i=3;i<data.Length;i+=4) data[i]=255;
        for (int c=0;c<planes+(alpha ? 1 : 0);c++) {
            int dy=0;
            for (int y=0;y<height;y++) {
                int at=0;
                while (at<row.Length) {
                    int cmd=compression==0 ? row.Length-1 : (int)r.ReadSByte();
                    if (cmd==-128) continue;
                    int n=Math.Abs(cmd)+1;
                    if (at+n>row.Length) throw new InvalidDataException();
                    if (cmd<0) {
                        byte v=r.ReadByte();
                        while (n-->0) row[at++]=v;
                    } else {
                        int got=r.Read(row,at,n);
                        if (got!=n) throw new EndOfStreamException();
                        at+=n;
                    }
                }
                if (y!=(int)((dy+0.5)*height/h)) continue;
                for(int x=0,i=dy++*w*4;x<w;x++,i+=4) {
                    byte v=row[(int)((x+0.5)*width/w)*step];
                    if (c==planes) {
                        data[i+3]=v;
                        if (v!=0 && v!=255) for(int k=0;k<3;k++)
                            data[i+k]=(byte)Math.Max(0,255-(255-data[i+k])*255/v);
                    } else if (mode==1) data[i]=data[i+1]=data[i+2]=v;
                    else if (c==3) for(int k=0;k<3;k++) data[i+k]=(byte)(data[i+k]*v/255);
                    else data[i+2-c]=v;
                }
            }
        }
        var bitmap = BitmapSource.Create(w,h,72,72,PixelFormats.Bgra32,null,data,w*4);
        bitmap.Freeze();
        return bitmap;
    }
}
