using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

// Отчёт относится к исходному PDF, включая слои, скрытые только в просмотрщике.
sealed class PdfChecks : DockPanel
{
    internal sealed class Entry {
        public int Level;
        public string Label, Value;
    }
    internal sealed class Sheet {
        public int Level;
        public string SizeSource, WidthMm, HeightMm;
        public readonly Dictionary<string,Rect> Boxes = new Dictionary<string,Rect>();
        public readonly List<Entry> Values = new List<Entry>();
        public readonly List<Entry> Issues = new List<Entry>();
    }
    internal sealed class Report {
        public int Level;
        public string Error;
        public readonly List<Sheet> Pages = new List<Sheet>();
    }

    internal static Report Read(string file, int limit, CancellationToken token)
    {
        return QuickCheck.Run(file,limit,token,true,delegate(StreamReader input) {
            var result = new Report { Level = int.Parse(input.ReadLine()) };
            if (result.Level < 1 || result.Level > 3) throw new InvalidDataException();
            Sheet sheet = null;
            string line;
            while ((line = input.ReadLine()) != null) {
                var parts = line.Split('\t');
                if (parts.Length < 2) throw new InvalidDataException();
                switch (parts[0]) {
                    case "Error":
                        result.Error = parts[1];
                        return result;
                    case "Page":
                        if (parts.Length != 5) throw new InvalidDataException();
                        sheet = new Sheet { Level = int.Parse(parts[1]), SizeSource = parts[2],
                            WidthMm = parts[3], HeightMm = parts[4] };
                        if (sheet.Level < 1 || sheet.Level > 3) throw new InvalidDataException();
                        result.Pages.Add(sheet);
                        break;
                    case "Box":
                        if (sheet == null || parts.Length != 6) throw new InvalidDataException();
                        var p = parts.Skip(2).Select(v => double.Parse(v,CultureInfo.InvariantCulture)).ToArray();
                        sheet.Boxes.Add(parts[1],new Rect(new Point(p[0],p[1]),new Point(p[2],p[3])));
                        break;
                    case "End":
                        if (sheet == null || result.Pages.Count != int.Parse(parts[1]))
                            throw new InvalidDataException();
                        return result;
                    default:
                        int level = int.Parse(parts[0]);
                        if (sheet == null || level < 0 || level > 3) throw new InvalidDataException();
                        if (parts.Length == 2) sheet.Issues.Add(new Entry { Level = level, Value = parts[1] });
                        else sheet.Values.Add(new Entry { Level = level, Label = parts[1], Value = parts[2] });
                        break;
                }
            }
            throw new InvalidDataException();
        });
    }

    static readonly Brush muted = new SolidColorBrush(Color.FromRgb(103,108,119));
    static readonly Brush rule = new SolidColorBrush(Color.FromRgb(226,228,232));
    static readonly Brush[] ink = {
        new SolidColorBrush(Color.FromRgb(28,29,31)), new SolidColorBrush(Color.FromRgb(0,130,92)),
        new SolidColorBrush(Color.FromRgb(185,70,6)), new SolidColorBrush(Color.FromRgb(196,40,69))
    };
    static readonly string[] states = { "Checking…", "Passed", "Warnings", "Errors" };
    readonly StackPanel rows = new StackPanel { Margin = new Thickness(17,0,17,14) };
    readonly ScrollViewer scroll = new ScrollViewer { VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    readonly ScrollViewer otherPages = new ScrollViewer { VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
        Margin = new Thickness(17,0,17,0), Visibility = Visibility.Collapsed };
    readonly TextBlock status = Text("",muted,13,true);
    readonly TextBlock heading = Text("",ink[0],15,true);
    readonly Border badge = new Border { CornerRadius = new CornerRadius(5), Padding = new Thickness(8,3,8,3) };
    readonly Action<int> go;
    public event Action<Sheet> SheetChanged;
    public event Action<bool> HighlightLines;
    Report report;
    int page, limit, count;

    static TextBlock Text(string text, Brush color, double size = 13, bool bold = false)
    {
        return new TextBlock {
            Text = text, Foreground = color, FontSize = size, TextWrapping = TextWrapping.Wrap,
            FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal
        };
    }

    public PdfChecks(InkMeter meter, Action<int> navigate)
    {
        go = navigate;
        Background = Brushes.White;
        TextOptions.SetTextFormattingMode(this,TextFormattingMode.Display);
        var title = new DockPanel { Margin = new Thickness(17,14,17,13) };
        status.VerticalAlignment = VerticalAlignment.Center;
        badge.Child = status;
        SetDock(badge,Dock.Right);
        title.Children.Add(badge);
        heading.VerticalAlignment = VerticalAlignment.Center;
        title.Children.Add(heading);
        var top = new Border { Child = title, BorderBrush = rule, BorderThickness = new Thickness(0,0,0,1) };
        SetDock(top,Dock.Top);
        Children.Add(top);
        // Keep the live readout visible even with a long list of findings.
        SetDock(otherPages,Dock.Bottom);
        Children.Add(otherPages);
        SizeChanged += delegate { otherPages.MaxHeight = ActualHeight * 0.22; };
        SetDock(meter,Dock.Bottom);
        Children.Add(meter);
        scroll.Content = rows;
        Children.Add(scroll);
    }

    public async void Start(string file, int threshold, CancellationToken token)
    {
        limit = threshold;
        report = null;
        page = count = 0;
        Update();
        if (file == null) return;
        Report data;
        try {
            data = await Task.Run(() => Read(file,threshold,token),token);
        } catch (OperationCanceledException) { return; }
          catch (TimeoutException) { data = new Report { Error = "Preflight timed out after 90 seconds" }; }
          catch (Exception) { data = new Report { Error = "PDF report unavailable" }; }
        if (token.IsCancellationRequested) return;
        report = data;
        Update();
    }

    public void ShowPage(int index, int total)
    {
        if (page == index && count == total) return;
        page = index;
        count = total;
        Update();
    }

    void Section(string name)
    {
        var title = Text(name,ink[0],14,true);
        title.Margin = new Thickness(0,12,0,7);
        rows.Children.Add(title);
    }

    void Rule()
    {
        rows.Children.Add(new Border { Background = rule, Height = 1, Margin = new Thickness(0,9,0,0) });
    }

    void Field(string label, string value, Brush color)
    {
        var grid = new Grid { Margin = new Thickness(0,4,0,4) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(46,GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(54,GridUnitType.Star) });
        var caption = Text(label.Replace(" · L / T / R / B","\nL / T / R / B"),muted);
        caption.Margin = new Thickness(0,0,8,0);
        grid.Children.Add(caption);
        var data = Text(value,color);
        data.FontFamily = new FontFamily("IBM Plex Mono, Consolas, Segoe UI");
        Grid.SetColumn(data,1);
        grid.Children.Add(data);
        rows.Children.Add(grid);
    }

    public void Unavailable()
    {
        heading.Text = "Document";
        status.Text = "No data";
        rows.Children.Clear();
        if (SheetChanged != null) SheetChanged(null);
    }

    public void ShowLayout(PreviewSource doc, int index, string bits)
    {
        rows.Children.Clear();
        scroll.ScrollToTop();
        var size = doc.Dimensions(index);
        if (SheetChanged != null) SheetChanged(size);
        heading.Text = String.Format("{0} {1} of {2}",doc.IsLayout ? "Page" : "Artboard",index+1,doc.Count);
        status.Text = doc.IsLayout ? "InDesign" : "Illustrator";
        Section("Document");
        Field("Preview",doc.Native ? "Native" : "Thumbnail",ink[0]);
        if (doc.IsAI) Field("Color mode",doc.ColorMode ?? "Unavailable",ink[0]);
        if (doc.Native) {
            var name = doc.BoardName(index);
            if (!String.IsNullOrWhiteSpace(name)) Field("Name",name,ink[0]);
            Field("Layers",doc.Layers.Count.ToString(),ink[0]);
            if (bits != null) Field("Visible layers",bits.Count(c => c == '1').ToString(),ink[0]);
        }
        if (size == null) Field("Dimensions","Unavailable",muted);
        if (!String.IsNullOrWhiteSpace(doc.Notice) || !String.IsNullOrWhiteSpace(doc.Details)) {
            Rule();
            Section("Document findings");
            if (!String.IsNullOrWhiteSpace(doc.Notice)) rows.Children.Add(Text(doc.Notice,ink[2]));
            if (!String.IsNullOrWhiteSpace(doc.Details)) rows.Children.Add(Text(doc.Details,muted));
        }
    }

    void Update()
    {
        if (HighlightLines != null) HighlightLines(false);
        rows.Children.Clear();
        otherPages.Content = null;
        otherPages.Visibility = Visibility.Collapsed;
        scroll.ScrollToTop();
        badge.Background = Brushes.Transparent;
        heading.Text = count > 0 ? String.Format("Page {0} of {1}",page+1,count) : "";
        if (report == null) {
            if (SheetChanged != null) SheetChanged(null);
            status.Text = states[0];
            status.Foreground = muted;
            return;
        }
        if (report.Error != null || page >= report.Pages.Count || (count > 0 && count != report.Pages.Count)) {
            if (SheetChanged != null) SheetChanged(null);
            status.Text = "No data";
            status.Foreground = ink[3];
            Section(report.Error ?? "Page count differs from the preview");
            return;
        }
        status.Text = states[report.Level];
        status.Foreground = ink[report.Level];
        badge.Background = new SolidColorBrush(((SolidColorBrush)status.Foreground).Color) { Opacity = 0.09 };
        var sheet = report.Pages[page];
        if (SheetChanged != null) SheetChanged(sheet);
        heading.Text = String.Format("Page {0} of {1}",page+1,report.Pages.Count);
        var threshold = Text("Min. PPI · " + limit,muted,12);
        threshold.Margin = new Thickness(0,10,0,4);
        rows.Children.Add(threshold);
        var legend = new WrapPanel { Margin = new Thickness(0,0,0,6) };
        foreach (var name in PageGuides.Order.Reverse()) {
            if (!sheet.Boxes.ContainsKey(name)) continue;
            var item = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,3,12,3) };
            item.Children.Add(new Border { Background = PageGuides.ColorFor(name), Width = 12, Height = 2,
                Margin = new Thickness(0,0,5,0) });
            item.Children.Add(Text(name,ink[0],12,name == sheet.SizeSource));
            legend.Children.Add(item);
        }
        rows.Children.Add(legend);
        foreach (var field in sheet.Values) Field(field.Label,field.Value,ink[field.Level]);
        Rule();
        Section("Page findings");
        if (sheet.Issues.Count == 0) rows.Children.Add(Text("Passed",ink[1]));
        foreach (var issue in sheet.Issues) {
            var note = Text("•  " + issue.Value,ink[issue.Level]);
            if (issue.Value.StartsWith("Lines thinner than ",StringComparison.Ordinal)) {
                note.Background = Brushes.Transparent;
                note.MouseEnter += delegate { if (HighlightLines != null) HighlightLines(true); };
                note.MouseLeave += delegate { if (HighlightLines != null) HighlightLines(false); };
            }
            note.Margin = new Thickness(0,2,0,2);
            rows.Children.Add(note);
        }
        int[] others = Enumerable.Range(0,report.Pages.Count)
            .Where(i => i != page && report.Pages[i].Issues.Count > 0).ToArray();
        if (others.Length > 0) OtherPages(others);
    }

    // Не создаём тысячи элементов WPF при открытии большого каталога.
    void OtherPages(int[] indices)
    {
        var group = new StackPanel { Margin = new Thickness(0,0,0,10) };
        group.Children.Add(new Border { Background = rule, Height = 1 });
        var title = Text("Other pages",ink[0],14,true);
        title.Margin = new Thickness(0,10,0,4);
        group.Children.Add(title);
        otherPages.Content = group;
        otherPages.ScrollToTop();
        otherPages.Visibility = Visibility.Visible;
        Action<int> append = null;
        append = offset => {
            int end = Math.Min(indices.Length,offset+12);
            for (int i = offset; i < end; i++) {
                int target = indices[i];
                var other = report.Pages[target];
                var text = "Page " + (target+1) + "  ·  " + String.Join(" · ",other.Issues.Select(x => x.Value));
                var link = new Button { Content = Text(text,ink[other.Level]), Background = Brushes.White,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch, BorderThickness = new Thickness(0),
                    Padding = new Thickness(0,5,0,5), Cursor = System.Windows.Input.Cursors.Hand,
                    ToolTip = "Go to page " + (target+1), Focusable = false };
                link.Click += delegate { go(target); };
                group.Children.Add(link);
            }
            if (end < indices.Length) {
                var more = new Button { Content = "Show more", Background = Brushes.White, BorderBrush = rule };
                more.Click += delegate { group.Children.Remove(more); append(end); };
                group.Children.Add(more);
            }
        };
        append(0);
    }
}
