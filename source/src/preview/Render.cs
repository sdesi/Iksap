using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;
using System.Windows.Media.Imaging;
using System.Xml;
using Windows.Data.Pdf;
using Windows.Foundation;
using Windows.Storage;
using Windows.Storage.Streams;

static class Render
{
    internal static bool Tiles;
    static int MaxEdge { get { return Tiles ? 224 : 2400; } }
    internal static string Iksap;
    const string Formats = "|.pdf|.ai|.ait|.indd|.indt|.eps|.svg|.jpg|.jpeg|.jfif|.jpe|.png|.bmp|.gif|.tif|.tiff|.ico|.webp|.avif|.heic|.heif|.jxl|.wdp|.jxr|.psd|.psb|.dng|.nef|.arw|.cr2|.cr3|.raf|.rw2|.orf|";

    public static bool Supports(string path)
    {
        string ext = Path.GetExtension(path).ToLowerInvariant();
        return ext.Length > 1 && Formats.Contains("|" + ext + "|");
    }

    public static BitmapSource Read(string path, int page, out int pages)
    {
        using (var doc = new PreviewSource(path)) {
            var result = doc.Page(page, 1, null);
            pages = doc.Count;
            return result;
        }
    }

    internal static BitmapSource Picture(string path, int page, out int pages)
    {
        pages = 1;
        string ext = Path.GetExtension(path).ToLowerInvariant();
        if (ext == ".svg") {
            var start = new ProcessStartInfo(Iksap, "--preview-svg \"" + path + "\"") {
                UseShellExecute = false, RedirectStandardOutput = true, CreateNoWindow = true
            };
            using (var process = Process.Start(start))
            using (var data = new MemoryStream()) {
                process.StandardOutput.BaseStream.CopyTo(data);
                process.WaitForExit();
                if (process.ExitCode != 0) throw new InvalidDataException();
                data.Position = 0;
                return Decode(data);
            }
        }
        if (ext == ".ai" || ext == ".ait" || ext == ".indd" || ext == ".indt" || ext == ".eps") {
            bool layout = ext == ".indd" || ext == ".indt";
            // AI без PDF-совместимости тоже бывает PDF-контейнером с заглушкой.
            // INDD может содержать PDF и XMP от десятков размещённых иллюстраций.
            BitmapSource embedded = Thumbnail(path, layout, page, out pages);
            if (embedded == null) throw new NoPreview();
            return embedded;
        }
        if (ext == ".psd" || ext == ".psb") {
            try {
                using (var stream = Open(path)) return SmartPsd.Composite(stream,MaxEdge);
            } catch (IOException) {
            } catch (InvalidDataException) {}
            var thumb = Photoshop(path);
            if (thumb != null) return thumb;
        }
        return Raster(path);
    }

    static FileStream Open(string path)
    {
        return new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
    }

    public static BitmapSource Raster(string path)
    {
        using (var stream = Open(path)) return Decode(stream);
    }

    internal static string ImageMode(string file)
    {
        string ext = Path.GetExtension(file).ToLowerInvariant();
        if (ext == ".svg") return "RGB";
        try {
            using (var stream = Open(file)) {
                if (ext == ".psd" || ext == ".psb") {
                    stream.Position = 24;
                    if (stream.ReadByte() != 0) return null;
                    int mode = stream.ReadByte();
                    return mode == 4 ? "CMYK" : mode == 3 ? "RGB" : null;
                }
                var frame = BitmapFrame.Create(stream,BitmapCreateOptions.IgnoreImageCache,BitmapCacheOption.None);
                var format = frame.Format.ToString().ToUpperInvariant();
                if (format.Contains("CMYK")) return "CMYK";
                if (format.Contains("RGB") || format.Contains("BGR") || format.Contains("INDEXED")) return "RGB";
            }
        } catch (Exception) {}
        return null;
    }

    static int Orientation(BitmapFrame frame)
    {
        try {
            var meta = frame.Metadata as BitmapMetadata;
            if (meta != null) return Convert.ToInt32(meta.GetQuery(meta.Format == "tiff" ?
                "/ifd/{ushort=274}" : "/app1/ifd/{ushort=274}"));
        } catch (Exception) { }
        return 1;
    }

    internal static string RasterInfo(string file)
    {
        string ext = Path.GetExtension(file).ToLowerInvariant();
        using (var stream = Open(file)) {
            if (ext == ".psd" || ext == ".psb") {
                var r = new BinaryReader(stream);
                if (Big(r) != 0x38425053) throw new InvalidDataException();
                stream.Position = 14;
                uint h = Big(r), w = Big(r);
                stream.Position = 24;
                return w + "\t" + h + "\t" + (r.ReadByte() == 0 && r.ReadByte() == 4 ? "CMYK" : "RGB");
            }
            var frame = BitmapFrame.Create(stream, BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreImageCache, BitmapCacheOption.None);
            int width = frame.PixelWidth, height = frame.PixelHeight;
            bool cmyk = frame.Format.ToString().ToUpperInvariant().Contains("CMYK");
            int rotation = Orientation(frame);
            if (rotation >= 5 && rotation <= 8) { int tmp = width; width = height; height = tmp; }
            string layers = "";
            if (ext == ".tif" || ext == ".tiff") layers = TiffLayers.Count(stream);
            return width + "\t" + height + "\t" + (cmyk ? "CMYK" : "RGB") + "\t" + layers;
        }
    }

    internal static BitmapSource Decode(Stream stream, int maxEdge = 0)
    {
        if (maxEdge == 0) maxEdge = MaxEdge;
        var frame = BitmapFrame.Create(stream, BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreImageCache, BitmapCacheOption.None);
        int width = frame.PixelWidth, height = frame.PixelHeight, orientation = Orientation(frame);
        stream.Position = 0;
        var image = new BitmapImage();
        image.BeginInit();
        image.CacheOption = BitmapCacheOption.OnLoad;
        image.StreamSource = stream;
        if (width >= height && width > maxEdge) image.DecodePixelWidth = maxEdge;
        if (height > width && height > maxEdge) image.DecodePixelHeight = maxEdge;
        if (orientation == 6 || orientation == 7) image.Rotation = Rotation.Rotate90;
        if (orientation == 3) image.Rotation = Rotation.Rotate180;
        if (orientation == 8 || orientation == 5) image.Rotation = Rotation.Rotate270;
        image.EndInit();
        image.Freeze();
        if (orientation == 2 || orientation == 4 || orientation == 5 || orientation == 7) {
            var flipped = new TransformedBitmap(image, new System.Windows.Media.ScaleTransform(
                orientation == 4 ? 1 : -1, orientation == 4 ? -1 : 1));
            flipped.Freeze();
            return flipped;
        }
        return image;
    }

    // WinRT: ждём только в потоке отрисовки, окно и значок трея остаются доступны.
    internal static T Wait<T>(IAsyncOperation<T> operation)
    {
        if (operation.Status == AsyncStatus.Started) {
            using (var done = new ManualResetEvent(false)) {
                operation.Completed = delegate { done.Set(); };
                done.WaitOne();
            }
        }
        return operation.GetResults();
    }

    internal static BitmapSource Pdf(PdfDocument doc, int page, double zoom)
    {
        using (var p = doc.GetPage((uint)page))
        using (var data = new InMemoryRandomAccessStream()) {
            double edge = Math.Min(4800, MaxEdge * Math.Max(1, zoom));
            double ratio = edge / Math.Max(p.Size.Width, p.Size.Height);
            var options = new PdfPageRenderOptions {
                  BitmapEncoderId = Windows.Graphics.Imaging.BitmapEncoder.BmpEncoderId,
                DestinationWidth = (uint)Math.Max(1, Math.Round(ratio * p.Size.Width)),
                DestinationHeight = (uint)Math.Max(1, Math.Round(ratio * p.Size.Height))
            };
              var job = p.RenderToStreamAsync(data, options);
              using (var done = new ManualResetEvent(false)) {
                  job.Completed = delegate { done.Set(); };
                  done.WaitOne();
              }
              job.GetResults();
              using (var reader = new DataReader(data.GetInputStreamAt(0))) {
                  var bytes = new byte[Wait(reader.LoadAsync((uint)data.Size))];
                  reader.ReadBytes(bytes);
                  using (var input = new MemoryStream(bytes)) return Decode(input, (int)edge);
              }
        }
    }

    // INDD хранит метаданные документа ближе к концу файла, AI обычно в начале.
    internal static BitmapSource Thumbnail(string path, bool layout, int page, out int pages)
    {
        pages = 1;
        var packet = DocumentPacket(path, layout);
        return packet == null ? null : Xmp(packet, page, out pages);
    }

    static string DocumentPacket(string path, bool layout)
    {
        using (var stream = Open(path)) {
            int length = (int)Math.Min(8 << 20, stream.Length);
            var buffer = new byte[length];
            for (int pass = 0; pass <= 1; pass++) {
                stream.Position = layout == (pass == 0) ? stream.Length - length : 0;
                int count = stream.Read(buffer, 0, length);
                var text = Encoding.UTF8.GetString(buffer, 0, count);
                int start = 0;
                string latest = null;
                var opener = text.Contains("<x:xmpmeta") ? "<x:xmpmeta" : "<x:xapmeta";
                var closer = "</" + opener.Substring(1) + ">";
                while ((start = text.IndexOf(opener, start, StringComparison.Ordinal)) >= 0) {
                    int end = text.IndexOf(closer, start, StringComparison.Ordinal);
                    if (end < 0) break;
                    int next = text.IndexOf(opener, start+1, StringComparison.Ordinal);
                    if (next >= 0 && next < end) { start = next; continue; }
                    string packet = text.Substring(start, end + closer.Length - start);
                    start = end + closer.Length;
                    if (layout ? packet.Contains("application/x-indesign") || packet.Contains("CreatorTool>Adobe InDesign") || packet.Contains("CreatorTool=\"Adobe InDesign")
                               : packet.Contains("Adobe Illustrator") || packet.Contains("application/vnd.adobe.illustrator")) {
                        latest = packet;
                        if (!layout) break;
                    }
                }
                if (latest != null) return latest;
                if (length == stream.Length) break;
            }
        }
        return null;
    }

    internal sealed class NoPreview : Exception {}

    internal static string DocumentProfile(string path, bool layout)
    {
        var packet = DocumentPacket(path, layout);
        if (packet == null) return null;
        try {
            const string ns = "http://ns.adobe.com/photoshop/1.0/";
            var settings = new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null };
            using (var reader = XmlReader.Create(new StringReader(packet), settings)) {
                while (reader.Read()) {
                    if (reader.NodeType != XmlNodeType.Element) continue;
                    if (reader.IsStartElement("ICCProfile", ns)) return reader.ReadElementContentAsString();
                    var value = reader.GetAttribute("ICCProfile", ns);
                    if (!String.IsNullOrWhiteSpace(value)) return value;
                }
            }
        } catch (XmlException) {}
        return null;
    }

    static BitmapSource Xmp(string packet, int page, out int pages)
    {
        pages = 1;
        try {
            var settings = new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null };
            var doc = new XmlDocument { XmlResolver = null };
            using (var input = XmlReader.Create(new StringReader(packet), settings)) doc.Load(input);
            var nodes = doc.SelectNodes("//*[local-name()='PageInfo']//*[local-name()='image'] | //*[local-name()='PageInfo']//@*[local-name()='image']");
            XmlNode node;
            if (nodes.Count > 0) {
                pages = nodes.Count;
                node = nodes[page];
            } else {
                node = doc.SelectSingleNode("//*[local-name()='Thumbnails']//*[local-name()='image'] | //*[local-name()='Thumbnails']//@*[local-name()='image']");
            }
            if (node == null) return null;
            using (var data = new MemoryStream(Convert.FromBase64String(node.InnerText)))
                return Decode(data);
        } catch (Exception) { return null; }
    }

    static uint Big(BinaryReader r)
    {
        return (uint)System.Net.IPAddress.NetworkToHostOrder(r.ReadInt32());
    }

    static BitmapSource Photoshop(string path)
    {
        using (var r = new BinaryReader(Open(path))) {
            var s = r.BaseStream;
            if (Big(r) != 0x38425053) return null; // 8BPS
            s.Position = 26;
            uint mode = Big(r);
            s.Position += mode;
            uint length = Big(r);
            long end = Math.Min(s.Length, s.Position + length);
            while (s.Position + 12 <= end && Big(r) == 0x3842494d) { // 8BIM
                int id = (r.ReadByte() << 8) + r.ReadByte();
                int name = r.ReadByte();
                s.Position += name + ((name + 1) & 1);
                uint size = Big(r);
                if (s.Position + size > end) break;
                if (id == 1036 && size > 28 && size < (16 << 20)) {
                    s.Position += 28;
                    using (var data = new MemoryStream(r.ReadBytes((int)size-28))) return Decode(data);
                }
                s.Position += (long)size + (size & 1);
            }
        }
        return null;
    }
}
