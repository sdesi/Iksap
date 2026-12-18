using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;

sealed class InddEngine : CraftEngine
{
    const string Digest = "6AD7EB780351E3FEE36B12C2627BD6002F2E469E2F543019C1DE6164167BEE3B";
    class LayoutPage {
        public int index { get; set; }
        public string name { get; set; }
        public double[] bounds { get; set; }
    }
    class Spread { public LayoutPage[] pages { get; set; } }
    class Document {
        public int pageCount { get; set; }
        public Spread[] spreads { get; set; }
        public Layer[] layers { get; set; }
    }
    class Issue {
        public string kind { get; set; }
        public string message { get; set; }
        public int? page { get; set; }
    }
    class Result {
        public string[] warnings { get; set; }
    }
    class Preflight {
        public Issue[] issues { get; set; }
    }

    public InddEngine(CancellationToken token) : base(token) {}

    Result Execute(string command, object parameters)
    {
        return Tool<Result>("execute", new { command, @params = parameters });
    }

    public void Open(string file)
    {
        Start(file,"DesignCraft","0.22.0",Digest,"mcp");
        var opened = Execute("file.open", new { path = file });
        var doc = Tool<Document>("inspect_document", new {});
        if (doc.pageCount < 1 || doc.pageCount > 100000 || doc.spreads == null || doc.layers == null)
            throw new InvalidDataException();
        // У правой страницы разворота левая граница может быть ненулевой.
        // Экспорт принимает сквозной индекс страницы, а не номер разворота.
        Boards = new Box[doc.pageCount];
        foreach (var spread in doc.spreads) {
            foreach (var page in spread.pages) {
                var b = page.bounds;
                if (b == null || b.Length != 4 || b[2] <= b[0] || b[3] <= b[1] ||
                    page.index < 0 || page.index >= Boards.Length || Boards[page.index] != null)
                    throw new InvalidDataException();
                Boards[page.index] = new Box { name = page.name, width = b[2]-b[0], height = b[3]-b[1] };
            }
        }
        if (Boards.Any(b => b == null)) throw new InvalidDataException();
        Layers = doc.layers;
        RememberVisibility();
        // В режиме экспорта непечатаемые слои пропускаются. Делаем их доступными
        // для переключения только в сеансе просмотра, без сохранения документа.
        foreach (var l in Layers)
            if (l.printable == false) Execute("layer.set", new { l.id, printable = true });
        Warnings(opened.warnings);
    }

    void Warnings(string[] warnings)
    {
        var summary = new List<string>();
        var details = new List<string>();
        if (warnings != null && warnings.Length != 0) {
            summary.Add("Import warnings");
            details.AddRange(warnings.Take(6));
        }
        try {
            var report = Tool<Preflight>("execute",
                new { command = "preflight.run", @params = new { minPpi = 1 } });
            var issues = report == null ? null : report.issues;
            if (issues == null) throw new InvalidDataException();
            foreach (var group in issues.GroupBy(i => i.kind)) {
                string label;
                switch (group.Key) {
                    case "missingFont": label = "Missing fonts"; break;
                    case "missingLink": label = "Missing links"; break;
                    case "modifiedLink": label = "Modified links"; break;
                    case "overset": label = "Overset text"; break;
                    default: continue;
                }
                summary.Add(label + " · " + group.Count());
                details.AddRange(group.Take(5).Select(i =>
                    (i.page.HasValue ? "Page " + (i.page.Value+1) + " · " : "") + i.message));
            }
        } catch (InvalidDataException) {
            summary.Add("Resource check failed");
        }
        Notice = summary.Count == 0 ? "" :
            String.Join("     ", summary);
        Details = String.Join("\n", details);
    }

    protected override void SetLayer(long id, bool visible)
    {
        Execute("layer.set", new { id, visible });
    }

    protected override void Export(string path, int index, double scale, Rect bounds)
    {
        Tool<Result>("export_png", new { path, page = index, scale });
    }
}
