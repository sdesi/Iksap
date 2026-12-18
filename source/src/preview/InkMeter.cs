using System;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;

sealed class InkMeter : Border
{
    static readonly FontFamily mono = new FontFamily("IBM Plex Mono, Consolas");
    readonly Border swatch = new Border { Width = 19, Height = 19, CornerRadius = new CornerRadius(3),
        BorderBrush = WindowColors.Rule, BorderThickness = new Thickness(1), Margin = new Thickness(0,0,8,0) };
    readonly TextBlock mode = new TextBlock { FontSize = 12, Foreground = WindowColors.Secondary,
        VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(8,0,0,0) };
    readonly TextBlock total = new TextBlock { FontFamily = mono, FontSize = 12,
        VerticalAlignment = VerticalAlignment.Center };
    readonly TextBlock[] values = new TextBlock[4];
    readonly TextBlock heading = new TextBlock { Text = "CMYK", FontWeight = FontWeights.SemiBold };
    readonly UniformGrid rgbRow = new UniformGrid { Rows = 1, Margin = new Thickness(0,10,0,0) };
    readonly UniformGrid row = new UniformGrid { Rows = 1, Margin = new Thickness(0,10,0,0) };
    readonly TextBlock[] channels = new TextBlock[3];
    string colorMode;
    bool pdf;
    internal readonly TextBlock Compact = new TextBlock { FontFamily = mono, FontSize = 13,
        Margin = new Thickness(10,0,16,0), VerticalAlignment = VerticalAlignment.Center };
    readonly Image image;
    readonly byte[] pixel = new byte[4];
    readonly int[] ink = new int[4];
    CancellationTokenSource job;
    CmykMap map;
    internal event Action<BitmapSource> LinesChanged;
    BitmapSource rgb;
    bool sampled;

    public InkMeter(Image artwork)
    {
        image = artwork;
        image.Cursor = Cursors.Cross;
        image.MouseMove += delegate { Refresh(); };
        image.MouseEnter += delegate { Refresh(); };
        image.MouseLeave += delegate { Clear(); };
        image.SizeChanged += delegate { Refresh(); };

        BorderBrush = WindowColors.Rule;
        BorderThickness = new Thickness(0,1,0,0);
        Margin = new Thickness(17,0,17,0);
        Padding = new Thickness(0,12,0,12);
        var body = new StackPanel();
        Child = body;
        var title = new DockPanel();
        DockPanel.SetDock(total,Dock.Right);
        title.Children.Add(total);
        title.Children.Add(swatch);
        title.Children.Add(heading);
        title.Children.Add(mode);
        body.Children.Add(title);
        var colors = new[] { Color.FromRgb(0,157,209), Color.FromRgb(218,37,120),
            Color.FromRgb(242,192,0), Color.FromRgb(38,40,44) };
        for (int i=0; i<4; i++) {
            var cell = new StackPanel { Orientation = Orientation.Horizontal, Width = 57,
                HorizontalAlignment = i==0 ? HorizontalAlignment.Left : i==3 ? HorizontalAlignment.Right : HorizontalAlignment.Center };
            cell.Children.Add(new Border { Background = i == 3 ? WindowColors.Text : new SolidColorBrush(colors[i]), Width = 3,
                Height = 14, Margin = new Thickness(0,0,4,0) });
            values[i] = new TextBlock { FontSize = 13, FontFamily = mono };
            cell.Children.Add(values[i]);
            row.Children.Add(cell);
        }
        body.Children.Add(row);
        Brush[] primaries = { WindowColors.Error, WindowColors.Success, WindowColors.Blue };
        for (int i=0; i<3; i++) {
            channels[i] = new TextBlock { FontSize = 13, FontFamily = mono, Foreground = primaries[i], Width = 44,
                HorizontalAlignment = i==0 ? HorizontalAlignment.Left : i==1 ? HorizontalAlignment.Center : HorizontalAlignment.Right };
            rgbRow.Children.Add(channels[i]);
        }
        body.Children.Add(rgbRow);
        Clear();
    }

    public void Reset()
    {
        if (job != null) {
            job.Cancel();
            job.Dispose();
            job = null;
        }
        rgb = null;
        map = null;
        if (LinesChanged != null) LinesChanged(null);
        Clear();
    }

    public void Show(BitmapSource bitmap, string file, int page, string layers, bool samePage, string space = null)
    {
        pdf = file != null;
        colorMode = space;
        if (!samePage) Reset();
        rgb = bitmap.Format == PixelFormats.Bgra32 ? bitmap :
            new FormatConvertedBitmap(bitmap,PixelFormats.Bgra32,null,0);
        Dispatcher.BeginInvoke(new Action(delegate {
            Mouse.Synchronize();
            Refresh();
        }),System.Windows.Threading.DispatcherPriority.Loaded);
        if (file != null && !samePage) LoadMap(file,page,layers);
    }

    async void LoadMap(string file, int page, string layers)
    {
        job = new CancellationTokenSource();
        var token = job.Token;
        try {
            var result = await Task.Run(() => CmykMap.Read(file,page,layers,token),token);
            if (token.IsCancellationRequested) return;
            map = result;
            if (LinesChanged != null && map.Rgb != null) LinesChanged(map.Rgb.Lines);
        } catch (Exception) {
            if (token.IsCancellationRequested) return;
            // Keep the explicitly labeled display estimate when the optional renderer fails.
        }
        Refresh();
    }

    internal static void Estimate(int r, int g, int b, int[] ink)
    {
        int max = Math.Max(r,Math.Max(g,b));
        ink[0] = max == 0 ? 0 : ((max-r)*100+max/2)/max;
        ink[1] = max == 0 ? 0 : ((max-g)*100+max/2)/max;
        ink[2] = max == 0 ? 0 : ((max-b)*100+max/2)/max;
        ink[3] = ((255-max)*100+127)/255;
    }

    void Panel(bool showRgb)
    {
        heading.Text = showRgb ? "RGB" : "CMYK";
        rgbRow.Visibility = showRgb ? Visibility.Visible : Visibility.Collapsed;
        row.Visibility = showRgb ? Visibility.Collapsed : Visibility.Visible;
    }

    void Clear()
    {
        sampled = false;
        swatch.Background = null;
        mode.Text = "";
        Panel(!pdf && colorMode != "CMYK");
        if (rgbRow.Visibility == Visibility.Visible) {
            total.Text = "HEX —";
            for (int i=0; i<3; i++) channels[i].Text = "RGB"[i] + " —";
            Compact.Text = "RGB    —    —    —   #——————";
            return;
        }
        total.Text = "Total —";
        for (int i=0; i<4; i++) values[i].Text = "CMYK"[i] + " —";
        Compact.Text = "C —   M —   Y —   K —";
    }

    public void Refresh()
    {
        var window = Window.GetWindow(image);
        if (rgb == null || window == null) return;
        Point point = Mouse.GetPosition(image);
        double x = point.X/image.ActualWidth, y = point.Y/image.ActualHeight;
        // WPF can leave IsMouseOver stale when changing files under a stationary pointer.
        if (!(x >= 0 && x < 1 && y >= 0 && y < 1) ||
            (!image.IsMouseOver && window.InputHitTest(Mouse.GetPosition(window)) != image)) {
            if (sampled) Clear();
            return;
        }
        // Read the underlying bitmap, never the guides, cursor or screen pixels.
        var rect = new Int32Rect((int)(x*rgb.PixelWidth),(int)(y*rgb.PixelHeight),1,1);
        rgb.CopyPixels(rect,pixel,4,0);
        int a = pixel[3];
        byte r = (byte)(255-((255-pixel[2])*a+127)/255);
        byte g = (byte)(255-((255-pixel[1])*a+127)/255);
        byte b = (byte)(255-((255-pixel[0])*a+127)/255);
        swatch.Background = new SolidColorBrush(Color.FromRgb(r,g,b));
        bool showRgb = pdf ? map != null && map.Rgb != null && map.Rgb.Contains(x,y) : colorMode != "CMYK";
        Panel(showRgb);
        if (showRgb) {
            mode.Text = pdf ? "PDF render" : "Preview";
            string hex = String.Format("#{0:X2}{1:X2}{2:X2}",r,g,b);
            total.Text = "HEX " + hex;
            channels[0].Text = String.Format("R {0,3}",r);
            channels[1].Text = String.Format("G {0,3}",g);
            channels[2].Text = String.Format("B {0,3}",b);
            Compact.Text = String.Format("RGB  {0,3}  {1,3}  {2,3}   {3}",r,g,b,hex);
            sampled = true;
            return;
        }
        if (map != null) map.Sample(x,y,ink);
        else Estimate(r,g,b,ink);
        mode.Text = map == null ? "RGB estimate" : "PDF render";
        int sum = 0;
        for (int i=0; i<4; i++) {
            values[i].Text = String.Format("{0} {1,3}%", "CMYK"[i],ink[i]);
            sum += ink[i];
        }
        total.Text = "Total " + sum + "%";
        Compact.Text = String.Format("{0}C {1,3}%  M {2,3}%  Y {3,3}%  K {4,3}%  ·  {5,3}%",
            map == null ? "RGB estimate  " : "",ink[0],ink[1],ink[2],ink[3],sum);
        sampled = true;
    }
}
