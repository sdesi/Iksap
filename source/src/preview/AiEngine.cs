using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;

sealed class AiEngine : CraftEngine
{
    class Model {
        public string colorMode { get; set; }
        public Box[] artboards { get; set; }
        public Layer[] nodes { get; set; }
        public int total { get; set; }
        public string[] warnings { get; set; }
        public object[] missingLinks { get; set; }
        public object[] modifiedLinks { get; set; }
    }
    const string Digest = "251832107D423D7A1E3717E429C278107EBCB9204DB0BC1C526C28FA1217B283";
    string warning;
    Rect artwork = Rect.Empty;
    internal bool Outside { get; private set; }
    internal string ColorMode { get; private set; }

    public AiEngine(CancellationToken token) : base(token) {}

    public void Open(string file, Func<Process> prepareCopy)
    {
        Start(file,"VectorCraft","0.26.0",Digest,"--safe-mode mcp --headless");
        Model opened;
        try {
            opened = Import(file);
        } catch (InvalidDataException ex) {
            if (!ex.Message.Contains("Zstandard")) throw;
            // Только после ошибки распаковки. Studio проверяет блок и возвращает копию.
            var path = Path.Combine(folder,"retry.ai");
            using (var helper = prepareCopy())
            using (var output = File.Create(path)) {
                helper.StandardOutput.BaseStream.CopyTo(output);
                helper.WaitForExit();
                if (helper.ExitCode != 0) throw;
            }
            opened = Import(path);
            warning = "AI 24 compatibility · temporary copy";
        }
        if ((opened.missingLinks != null && opened.missingLinks.Length > 0) ||
            (opened.modifiedLinks != null && opened.modifiedLinks.Length > 0))
            warning = "Check linked files";
        Details = String.Join("\n", opened.warnings ?? new string[0]);
        if (warning == null && Details.Length > 0) warning = "Some artwork may look different";
        var m = Call("document.inspect", new { kind = "Layer", depth = 0, childLimit = 0, limit = 10000 });
        Boards = m.artboards;
        var mode = (m.colorMode ?? "").ToUpperInvariant();
        if (mode == "RGB" || mode == "CMYK") ColorMode = mode;
        Layers = m.nodes;
        if (Boards == null || Boards.Length == 0 || Layers == null || m.total > Layers.Length)
            throw new InvalidDataException();
        RememberVisibility();
        foreach (var layer in Layers)
            if (layer.bounds != null) artwork.Union(layer.bounds.Area);
        Outside = !artwork.IsEmpty && artwork.Width > 0 && artwork.Height > 0 &&
            !Boards.Any(b => b.Area.IntersectsWith(artwork));
    }

    Model Import(string path)
    {
        var m = Call("document.open", new { path, editingData = "always" });
        var warnings = String.Join("\n", m.warnings ?? new string[0]);
        if (warnings.Contains("only the PDF-compatible part") || warnings.Contains("Zstandard compression"))
            throw new InvalidDataException(warnings);
        return m;
    }

    Model Call(string command, object parameters)
    {
        return Tool<Model>("run_command", new { command, @params = parameters });
    }

    protected override void SetLayer(long id, bool visible)
    {
        Call("layer.setProps", new { id, visible });
    }

    protected override Rect Bounds(int index)
    {
        var bounds = base.Bounds(index);
        if (Outside) { bounds = artwork; bounds.Inflate(4,4); }
        return bounds;
    }

    protected override void Export(string path, int index, double scale, Rect bounds)
    {
        Model rendered = Outside
            ? Call("document.export", new { path, scale, background = "white",
                rect = new [] { bounds.X,bounds.Y,bounds.Width,bounds.Height } })
            : Call("document.export", new { path, scale, background = "white", artboard = index });
        Notice = warning;
        var notes = String.Join("\n", rendered.warnings ?? new string[0]);
        if (notes.Length > 0) {
            Notice = notes.Contains("fallback font") ? "Font substitution" : "Rendering warnings";
            if (!Details.Contains(notes)) Details = (Details + "\n" + notes).Trim();
        }
        if (Outside) Notice = "Artwork outside the artboard";
    }
}
