using System;
using System.Globalization;
using System.Windows;
using System.Windows.Media;

// Coordinates in the report are relative to the rendered crop, in display orientation.
sealed class PageGuides : FrameworkElement
{
    internal const double Gutter = 32;
    internal static readonly string[] Order = { "MediaBox","CropBox","ArtBox","BleedBox","TrimBox" };
    static readonly Brush[] colors = {
        new SolidColorBrush(Color.FromRgb(115,125,140)),
        new SolidColorBrush(Color.FromRgb(34,112,192)),
        new SolidColorBrush(Color.FromRgb(138,84,184)),
        new SolidColorBrush(Color.FromRgb(214,55,79)),
        new SolidColorBrush(Color.FromRgb(0,141,96))
    };
    static readonly Pen hairline = new Pen(new SolidColorBrush(Color.FromRgb(158,167,179)),1);
    static readonly Brush ink = new SolidColorBrush(Color.FromRgb(52,59,69));
    static readonly Typeface face = new Typeface("IBM Plex Mono, Consolas, Segoe UI");
    PdfChecks.Sheet sheet;
    bool outlines = true;

    internal static Brush ColorFor(string name) { return colors[Array.IndexOf(Order,name)]; }

    public void Show(PdfChecks.Sheet data, bool drawBoxes)
    {
        sheet = data;
        outlines = drawBoxes;
        InvalidateVisual();
    }

    protected override void OnRender(DrawingContext dc)
    {
        if (sheet == null || ActualWidth <= Gutter || ActualHeight <= Gutter) return;
        var page = new Rect(Gutter,Gutter,ActualWidth-Gutter,ActualHeight-Gutter);
        Rect measured = page;
        dc.PushClip(new RectangleGeometry(page));
        foreach (var name in Order) {
            Rect box;
            if (!sheet.Boxes.TryGetValue(name,out box)) continue;
            var r = new Rect(page.X + box.X*page.Width,page.Y + box.Y*page.Height,
                box.Width*page.Width,box.Height*page.Height);
            if (name == sheet.SizeSource && page.Contains(r)) measured = r;
            if (!outlines || !page.IntersectsWith(r) || r.Width < 1 || r.Height < 1) continue;
            var pen = new Pen(ColorFor(name),1);
            if (name == "BleedBox") pen.DashStyle = DashStyles.Dash;
            if (name == "ArtBox") pen.DashStyle = DashStyles.Dot;
            // Keep the outside stroke inside the bitmap without inventing off-page edges.
            r.Inflate(-0.5,-0.5);
            dc.DrawRectangle(null,new Pen(new SolidColorBrush(Color.FromArgb(120,255,255,255)),2.5),r);
            dc.DrawRectangle(null,pen,r);
        }
        dc.Pop();
        Dimension(dc,measured.Left,measured.Right,sheet.WidthMm);
        dc.PushTransform(new TranslateTransform(0,ActualHeight));
        dc.PushTransform(new RotateTransform(-90));
        Dimension(dc,ActualHeight-measured.Bottom,ActualHeight-measured.Top,sheet.HeightMm);
        dc.Pop();
        dc.Pop();
    }

    void Dimension(DrawingContext dc,double start,double end,string mm)
    {
        var label = new FormattedText(mm+" mm",CultureInfo.InvariantCulture,FlowDirection.LeftToRight,
            face,13,ink,VisualTreeHelper.GetDpi(this).PixelsPerDip);
        double center = (start+end)/2, gap = label.Width/2+9, y = 15.5;
        if (end-start > 2*gap+8) {
            dc.DrawLine(hairline,new Point(start,y),new Point(center-gap,y));
            dc.DrawLine(hairline,new Point(center+gap,y),new Point(end,y));
            foreach (double x in new[]{start,end})
                dc.DrawLine(hairline,new Point(x,y-5),new Point(x,y+5));
        }
        dc.DrawText(label,new Point(center-label.Width/2, y-label.Height/2));
    }
}
