using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

// Один прозрачный слой в границах списка. Мышь и клавиатура остаются у Проводника.
sealed class SelectionHighlight : IDisposable
{
    [DllImport("user32")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32")] static extern bool ShowWindow(IntPtr window, int cmd);
    [DllImport("user32")] static extern int GetDpiForWindow(IntPtr window);
    [DllImport("user32")] static extern bool GetCursorPos(out System.Drawing.Point cursor);
    [DllImport("user32")] static extern IntPtr WindowFromPoint(System.Drawing.Point cursor);
    [DllImport("user32")] static extern bool IsChild(IntPtr parent, IntPtr child);

    // Explorer already paints its selection. Blend over it without hiding text or icons.
    readonly Brush[] fills = new Brush[4], tips = new Brush[4];
    readonly Pen[] edges = new Pen[4];
    bool dark;

    void SetTone(int state, Color overlay, Color edge, Color tip)
    {
        fills[state] = new SolidColorBrush(overlay);
        edges[state] = new Pen(new SolidColorBrush(edge),1);
        tips[state] = new SolidColorBrush(tip);
    }

    void SyncTheme()
    {
        try {
            dark = Equals(Microsoft.Win32.Registry.GetValue(
                @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme",1),0);
        } catch (System.Security.SecurityException) { dark = false; }
          catch (UnauthorizedAccessException) { dark = false; }
          catch (IOException) { dark = false; }
        if (dark) {
            SetTone(1,Color.FromArgb(85,0,126,60),Color.FromRgb(41,162,100),Color.FromRgb(10,48,33));
            SetTone(2,Color.FromArgb(88,169,102,0),Color.FromRgb(207,144,36),Color.FromRgb(64,43,12));
            SetTone(3,Color.FromArgb(90,180,35,29),Color.FromRgb(216,84,78),Color.FromRgb(57,29,32));
        } else {
            SetTone(1,Color.FromArgb(60,74,240,126),Color.FromRgb(89,194,139),Color.FromRgb(224,248,233));
            SetTone(2,Color.FromArgb(78,255,196,28),Color.FromRgb(228,167,48),Color.FromRgb(255,243,207));
            SetTone(3,Color.FromArgb(78,255,117,95),Color.FromRgb(238,124,115),Color.FromRgb(255,232,230));
        }
        previous = null;
    }

    IntPtr SettingsChanged(IntPtr hwnd, int message, IntPtr w, IntPtr l, ref bool handled)
    {
        if (message == 0x001A) SyncTheme(); // WM_SETTINGCHANGE
        return IntPtr.Zero;
    }
    readonly DrawingVisual visual = new DrawingVisual();
    readonly Stopwatch hover = new Stopwatch();
    HwndSource source;
    string target;
    Rect area;
    List<KeyValuePair<Rect,int>> previous;
    bool tipVisible;

    public void Hide()
    {
        if (source != null && !area.IsEmpty) ShowWindow(source.Handle,0);
        area = Rect.Empty;
        target = null;
    }

    public void Draw(IntPtr view, Rect bounds, IEnumerable<QuickCheck.Item> files)
    {
        if (bounds.IsEmpty || bounds.Width < 24 || bounds.Height < 16) { Hide(); return; }
        if (source == null) {
            var config = new HwndSourceParameters("Iksap · Quick Preflight") {
                WindowStyle = unchecked((int)0x80000000), // WS_POPUP
                ExtendedWindowStyle = 0x08000000 | 0x80 | 0x20, // NOACTIVATE | TOOLWINDOW | TRANSPARENT
                UsesPerPixelOpacity = true, Width = 1, Height = 1
            };
            source = new HwndSource(config);
            source.RootVisual = visual;
            source.AddHook(SettingsChanged);
            SyncTheme();
        }
        var scale = GetDpiForWindow(view)/96.0;
        System.Drawing.Point mouse;
        GetCursorPos(out mouse);
        QuickCheck.Item pointed = null;
        var highlights = new List<KeyValuePair<Rect,int>>();
        foreach (var item in files) {
            var r = item.Bounds;
            if (item.State == 0 || r.Width < 2 || r.Height < 2) continue;
            var visible = Rect.Intersect(r,bounds);
            if (visible.Width < 1 || visible.Height < 1) continue;
            var hit = WindowFromPoint(new System.Drawing.Point((int)(visible.Left+visible.Width/2),
                (int)(visible.Top+visible.Height/2)));
            if (hit != view && !IsChild(view,hit)) continue;
            if (visible.Contains(mouse.X,mouse.Y)) pointed = item;
            // Не рисуем ложную границу там, где строку обрезает край окна.
            r.Offset(-bounds.Left,-bounds.Top);
            r.Inflate(-0.5,-0.5);
            highlights.Add(new KeyValuePair<Rect,int>(r,item.State));
        }
        if (highlights.Count == 0) { Hide(); return; }
        if (pointed == null) target = null;
        else if (target != pointed.Path) { target = pointed.Path; hover.Restart(); }
        bool showTip = pointed != null && hover.ElapsedMilliseconds >= 800 && bounds.Width > 160*scale;
        if (bounds == area && !showTip && !tipVisible && previous != null && highlights.SequenceEqual(previous)) return;
        previous = highlights;
        tipVisible = showTip;
        using (var dc = visual.RenderOpen()) {
            dc.PushTransform(new MatrixTransform(source.CompositionTarget.TransformFromDevice));
            foreach (var h in highlights)
                dc.DrawRoundedRectangle(fills[h.Value],edges[h.Value],h.Key,1.5*scale,1.5*scale);
            if (showTip) {
                dc.PushTransform(new ScaleTransform(scale,scale));
                Tip(dc,pointed,(mouse.X-bounds.Left)/scale,(mouse.Y-bounds.Top)/scale,
                    bounds.Width/scale,bounds.Height/scale);
                dc.Pop();
            }
            dc.Pop();
        }
        if (area != bounds) {
            area = bounds;
            SetWindowPos(source.Handle,new IntPtr(-1),(int)bounds.Left,(int)bounds.Top,
                (int)bounds.Width,(int)bounds.Height,0x50); // SWP_NOACTIVATE | SWP_SHOWWINDOW
        }
    }

    void Tip(DrawingContext dc, QuickCheck.Item item, double x, double y, double w, double h)
    {
        var name = Path.GetFileName(item.Path);
        var text = new FormattedText(name + "\n" + item.Note,CultureInfo.CurrentCulture,
            FlowDirection.LeftToRight,new Typeface("IBM Plex Sans, Segoe UI"),13,dark ? Brushes.WhiteSmoke : Brushes.Black,1.0);
        text.SetFontWeight(FontWeights.Bold,0,name.Length);
        text.MaxTextWidth = Math.Min(365,w-34);
        text.MaxTextHeight = Math.Max(18,h-32);
        text.Trimming = TextTrimming.CharacterEllipsis;
        var width = text.Width + 26;
        var height = text.Height + 20;
        var left = Math.Max(4,Math.Min(x+16,w-width-5));
        var top = Math.Max(4,Math.Min(y+14,h-height-5));
        var box = new Rect(left,top,width,height);
        dc.DrawRoundedRectangle(tips[item.State],edges[item.State],box,7,7);
        dc.DrawRoundedRectangle(edges[item.State].Brush,null,new Rect(left,top+6,3,height-12),1.5,1.5);
        dc.DrawText(text,new Point(left+13,top+9));
    }

    public void Dispose() { if (source != null) source.Dispose(); }
}
