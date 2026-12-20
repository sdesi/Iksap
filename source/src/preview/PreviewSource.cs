using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;
using System.Windows.Media.Imaging;
using Windows.Data.Pdf;
using Windows.Storage;
using Windows.Storage.Streams;

// Один документ на окно. Храним PDF-источник для листания и повторной отрисовки при увеличении.
sealed class PreviewSource : IDisposable
{
    readonly string file;
    PdfDocument pdf;
    InMemoryRandomAccessStream modified;
    string visibility;
    public readonly List<string> Layers = new List<string>();
    public string Initial { get; private set; }
    public int Count { get; private set; }
    public bool IsPdf { get { return pdf != null; } }
    public bool LayersKnown { get; private set; }
    public bool IsAI { get; private set; }
    public string ColorMode { get; private set; }
    string outputProfile;
    public string RelatedPdf { get; private set; }
    public bool IsThumbnail { get; private set; }

    CraftEngine engine;
    public bool IsLayout { get; private set; }
    bool pdfAvailable;
    string fallback;
    public bool Native { get { return engine != null; } }
    public bool CanSwitch { get; private set; }
    public string Notice { get { return Native ? engine.Notice : fallback; } }
    public string Details { get { return Native ? engine.Details : null; } }
    public string BoardName(int index) { return Native ? engine.Boards[index].name : ""; }
    static string Clean(string text)
    {
        text = (text ?? "").Replace('\n',' ').Replace('\r',' ').Replace('\t',' ').Replace('\0',' ');
        return text.Length > 1024 ? text.Substring(0,1024) : text;
    }

    // UTF-8 records for the main window. An embedded preview has no editable layers.
    internal void WriteInfo()
    {
        if (IsThumbnail) {
            try { Page(0,1,null); }
            catch (Render.NoPreview) {
                Console.OutputEncoding = new UTF8Encoding(false);
                Console.WriteLine("Error\t" + Clean(Notice ?? "No embedded preview"));
                return;
            }
        }
        bool picture = !IsAI && !IsLayout && !IsPdf && !IsThumbnail;
        if (picture) ColorMode = Render.ImageMode(file);
        var profile = picture ? null : Render.DocumentProfile(file, IsLayout);
        if (String.IsNullOrWhiteSpace(profile)) profile = outputProfile;
        using (var output = new StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false))) {
            output.WriteLine("Document\t{0}\t{1}\t{2}\t{3}",Native ? "Native" : IsPdf ? "PDF" : picture ? "Image" : "Thumbnail",
                Clean(ColorMode), Clean(profile), Clean(Notice));
            if (Native && CanSwitch) output.WriteLine("Alternate");
            if (RelatedPdf != null) output.WriteLine("Related");
            for (int i=0; i<Count; ++i) {
                var size = Dimensions(i);
                output.WriteLine("Page\t{0}\t{1}\t{2}",size == null ? "" : size.WidthMm,
                    size == null ? "" : size.HeightMm,Clean(BoardName(i)));
            }
            for (int i=0; i<Layers.Count; ++i)
                output.WriteLine("Layer\t{0}\t{1}",Initial[i],Clean(Layers[i]));
            output.WriteLine("End");
        }
    }
    internal PdfChecks.Sheet Dimensions(int index)
    {
        if (pdf != null) {
            using (var page = pdf.GetPage((uint)index)) {
                return new PdfChecks.Sheet {
                    WidthMm = (page.Size.Width * 25.4 / 96).ToString("0.##",System.Globalization.CultureInfo.InvariantCulture),
                    HeightMm = (page.Size.Height * 25.4 / 96).ToString("0.##",System.Globalization.CultureInfo.InvariantCulture)
                };
            }
        }
        if (!Native || (engine is AiEngine && ((AiEngine)engine).Outside)) return null;
        var board = engine.Boards[index];
        if (!(board.width > 0 && board.height > 0)) return null;
        return new PdfChecks.Sheet {
            WidthMm = (board.width * 25.4 / 72).ToString("0.##",System.Globalization.CultureInfo.InvariantCulture),
            HeightMm = (board.height * 25.4 / 72).ToString("0.##",System.Globalization.CultureInfo.InvariantCulture)
        };
    }

    public PreviewSource(string path) : this(path, false, CancellationToken.None) {}

    internal PreviewSource(string path, bool alternate, CancellationToken cancel,
        Action<BitmapSource> loadingPreview = null)
    {
        file = path;
        Count = 1;
        string ext = Path.GetExtension(path).ToLowerInvariant();
        IsAI = ext == ".ai" || ext == ".ait";
        IsLayout = ext == ".indd" || ext == ".indt";
        IsThumbnail = IsAI || IsLayout || ext == ".eps";
        if (IsThumbnail) {
            var related = Path.ChangeExtension(path, ".pdf");
            if (File.Exists(related)) RelatedPdf = related;
        }
        if (IsLayout) {
            if (HasLayoutHeader(path)) {
                CanSwitch = true;
                if (!alternate) {
                    if (loadingPreview != null) {
                        int ignored;
                        var thumb = Render.Thumbnail(file, true, 0, out ignored);
                        CanSwitch = thumb != null;
                        if (thumb != null) loadingPreview(thumb);
                    }
                    cancel.ThrowIfCancellationRequested();
                    var layout = new InddEngine(cancel);
                    LoadEngine(layout, () => layout.Open(file), "DesignCraft", cancel);
                }
            }
            return;
        }
        if (ext != ".pdf" && !IsAI) return;
        // Grid previews use the original PDF visibility, without enumerating layers.
        if (!IsAI && Render.Tiles) {
            OpenPdf();
            return;
        }
        bool container = !IsAI || HasPdfHeader(file);
        string type = "unknown";
        if (container) {
            try { type = ReadLayers(); }
            catch (System.ComponentModel.Win32Exception) { Layers.Clear(); }
        }
        pdfAvailable = container && type != "ai-only" && type != "thumbnail";
        CanSwitch = type == "ai-pdf";
        if (IsAI && !alternate && type != "pdf" && type != "thumbnail") {
            var ai = new AiEngine(cancel);
            LoadEngine(ai, () => ai.Open(path, () => Helper("ai24")), "VectorCraft", cancel);
        }
        if (!Native && pdfAvailable) OpenPdf();
    }

    void LoadEngine(CraftEngine candidate, Action open, string name, CancellationToken cancel)
    {
        try {
            open();
            cancel.ThrowIfCancellationRequested();
            Count = candidate.Boards.Length;
            Layers.Clear();
            foreach (var l in candidate.Layers) {
                var prefix = l.path == null ? "" : new string(' ', Math.Min(8, l.path.Length)*3);
                Layers.Add(prefix + (String.IsNullOrWhiteSpace(l.name) ? "Layer " + l.id : l.name));
            }
            Initial = candidate.Initial;
            IsThumbnail = false;
            LayersKnown = true;
            engine = candidate;
            if (candidate is AiEngine) ColorMode = ((AiEngine)candidate).ColorMode;
        } catch (Exception ex) {
            candidate.Dispose();
            cancel.ThrowIfCancellationRequested();
            fallback = ex is FileNotFoundException ? "Module " + name + " is not installed" :
                IsLayout ? "Could not reconstruct INDD layout" : "Could not read AI layers";
            CanSwitch = false;
        }
    }

    static bool HasLayoutHeader(string path)
    {
        using (var stream = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) {
            var b = new byte[16];
            return stream.Read(b,0,b.Length) == b.Length &&
                BitConverter.ToString(b) == "06-06-ED-F5-D8-1D-46-E5-BD-31-EF-E7-FE-74-B7-1D";
        }
    }

    void OpenPdf()
    {
        try {
            var input = Render.Wait(StorageFile.GetFileFromPathAsync(file));
            pdf = Render.Wait(PdfDocument.LoadFromFileAsync(input));
            Count = (int)pdf.PageCount;
            IsThumbnail = false;
        } catch (Exception) {
            if (!IsAI) throw;
            Layers.Clear();
            pdf = null;
            IsThumbnail = true;
        }
    }

    static bool HasPdfHeader(string path)
    {
        using (var f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete)) {
            var b = new byte[1024];
            return Encoding.ASCII.GetString(b, 0, f.Read(b,0,b.Length)).Contains("%PDF-");
        }
    }

    Process Helper(string mode)
    {
        return Process.Start(new ProcessStartInfo(Render.Iksap, "--preview-pdf " + mode + " \"" + file + "\"") {
            UseShellExecute = false, RedirectStandardOutput = true, CreateNoWindow = true,
            StandardOutputEncoding = Encoding.UTF8
        });
    }

    string ReadLayers()
    {
        if (String.IsNullOrEmpty(Render.Iksap)) return "unknown";
        using (var process = Helper("info")) {
            string type = process.StandardOutput.ReadLine();
            var states = new StringBuilder();
            string line;
            while ((line = process.StandardOutput.ReadLine()) != null) {
                if (line.StartsWith("Profile\t")) { outputProfile = line.Substring(8); continue; }
                if (line.Length < 2) continue;
                states.Append(line[0]);
                Layers.Add(line.Substring(1));
            }
            process.WaitForExit();
            LayersKnown = process.ExitCode == 0 && (type == "pdf" || type == "ai-pdf");
            if (!LayersKnown) Layers.Clear();
            Initial = visibility = LayersKnown ? states.ToString() : null;
            return type ?? "unknown";
        }
    }

    // Копия с временной видимостью слоёв передаётся по каналу, без записи документа на диск.
    void SwitchLayers(string bits)
    {
        if (bits.Length != Layers.Count || bits.Length == 0 || bits.Length > 30000 ||
            bits.Trim('0','1').Length != 0) throw new InvalidDataException();
        var copy = new InMemoryRandomAccessStream();
        try {
            using (var process = Helper(bits))
            using (var writer = new DataWriter(copy)) {
                var chunk = new byte[65536];
                int n;
                while ((n = process.StandardOutput.BaseStream.Read(chunk, 0, chunk.Length)) > 0) {
                    if (n == chunk.Length) writer.WriteBytes(chunk);
                    else {
                        var last = new byte[n];
                        Array.Copy(chunk, last, n);
                        writer.WriteBytes(last);
                    }
                    if (writer.UnstoredBufferLength >= 1048576) Render.Wait(writer.StoreAsync());
                }
                process.WaitForExit();
                if (process.ExitCode != 0) throw new InvalidDataException();
                Render.Wait(writer.StoreAsync());
                writer.DetachStream();
            }
            copy.Seek(0);
            var next = Render.Wait(PdfDocument.LoadFromStreamAsync(copy));
            if (modified != null) modified.Dispose();
            modified = copy;
            pdf = next;
            visibility = bits;
        } catch {
            copy.Dispose();
            throw;
        }
    }

    public BitmapSource Page(int index, double zoom, string bits)
    {
        if (Native) {
            try { return engine.Page(index,zoom,bits); }
            catch (Exception) {
                if (bits != null || index != 0) throw;
                engine.Dispose();
                engine = null;
                Layers.Clear();
                Initial = null;
                Count = 1;
                IsThumbnail = true;
                CanSwitch = false;
                fallback = IsLayout ? "Could not render INDD" : "Could not render AI";
                if (pdfAvailable) {
                    ReadLayers();
                    OpenPdf();
                }
            }
        }
        if (pdf != null) {
            if (bits != null && bits != visibility) SwitchLayers(bits);
            return Render.Pdf(pdf, index, zoom);
        }
        int count;
        var image = Render.Picture(file, index, out count);
        ColorMode = IsThumbnail || Render.Tiles ? null : Render.ImageMode(file);
        Count = count;
        return image;
    }

    public void Dispose()
    {
        if (engine != null) engine.Dispose();
        engine = null;
        if (modified != null) modified.Dispose();
        modified = null;
        pdf = null;
    }
}
