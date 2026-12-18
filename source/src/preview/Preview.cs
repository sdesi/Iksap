using System;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Forms = System.Windows.Forms;

sealed class Preview : Window
{
    static Preview active;
    internal static int PpiLimit = 300;
    static readonly SemaphoreSlim slot = new SemaphoreSlim(1,1);
    static readonly Brush accent = WindowColors.Accent;
    readonly Explorer.Listing files;
    readonly Image image = new Image { Stretch = Stretch.Uniform };
    readonly Grid surface = new Grid { HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center };
    readonly PageGuides guides = new PageGuides { IsHitTestVisible = false };
    readonly Button boxes;
    PdfChecks.Sheet sheet;
    bool showBoxes = true;
    int wheelDelta, requestedPage;
    readonly ScrollViewer canvas = new ScrollViewer {
        HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
        HorizontalContentAlignment = HorizontalAlignment.Center,
        VerticalContentAlignment = VerticalAlignment.Center
    };
    readonly TextBlock message = new TextBlock {
        Background = WindowColors.Background, Foreground = WindowColors.Secondary, Padding = new Thickness(14),
        TextWrapping = TextWrapping.Wrap, HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center
    };
    readonly StackPanel checks = new StackPanel { Margin = new Thickness(14,8,14,8) };
    readonly DockPanel sidebar = new DockPanel { Background = WindowColors.Background };
    readonly Grid right = new Grid { Visibility = Visibility.Collapsed };
    readonly PdfChecks report;
    readonly InkMeter meter;
    readonly Viewbox compact;
    bool pdfFile, layoutFile;
    readonly StackPanel bar = new StackPanel { Orientation = Orientation.Horizontal };
    readonly TextBlock position = new TextBlock { VerticalAlignment = VerticalAlignment.Center };
    readonly Button previous, next, minus, fit, plus, related, layers, switchMode;
    readonly TextBlock heading = new TextBlock { FontWeight = FontWeights.SemiBold, Margin = new Thickness(14,14,14,0) };
    readonly TextBlock notice = new TextBlock {
        Background = WindowColors.Notice,
        Foreground = WindowColors.Warning,
        TextTrimming = TextTrimming.CharacterEllipsis, Padding = new Thickness(14,5,14,5)
    };
    CancellationTokenSource cancellation = new CancellationTokenSource();
    bool alternate;
    PreviewSource source;
    int page;
    double zoom = 1;
    string bits, path, pending;
    bool loading;

    public static bool CloseActive()
    {
        if (active == null) return false;
        active.Close();
        return true;
    }

    public static void Open(Explorer.Listing selection)
    {
        var window = new Preview(selection);
        active = window;
        window.Show();
        window.Activate();
        window.Navigate(selection.Current);
    }

    Preview(string file) : this(new Explorer.Listing(file)) {}

    Preview(Explorer.Listing selection)
    {
        files = selection;
        WindowStyle = WindowStyle.SingleBorderWindow;
        Icon = BitmapSource.Create(16, 16, 96, 96, PixelFormats.Bgr32, null, new byte[16*16*4], 16*4);
        ResizeMode = ResizeMode.CanResize;
        ShowInTaskbar = true;
        FontFamily = new FontFamily("IBM Plex Sans, Segoe UI");
        FontSize = 14;
        WindowColors.Attach(this);
        var area = Forms.Screen.FromPoint(Forms.Cursor.Position).WorkingArea;
        double scale = SystemParameters.PrimaryScreenWidth / Forms.Screen.PrimaryScreen.Bounds.Width;
        MinWidth = 570;
        MinHeight = 330;
        Width = Math.Max(MinWidth, Math.Round(area.Width * scale * 0.76));
        Height = Math.Max(MinHeight, Math.Round(area.Height * scale * 0.85));
        Left = Math.Round((area.X + area.Width / 2.0) * scale - Width / 2);
        Top = Math.Round((area.Y + area.Height / 2.0) * scale - Height / 2);

        var root = new DockPanel { Background = Background };
        Content = root;
        var footer = new Grid { Background = WindowColors.Background, Height = 48 };
        meter = new InkMeter(image);
        compact = new Viewbox { Child = meter.Compact, StretchDirection = StretchDirection.DownOnly,
            HorizontalAlignment = HorizontalAlignment.Right };
        footer.ColumnDefinitions.Add(new ColumnDefinition());
        footer.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(compact,1);
        footer.Children.Add(compact);
        bar.Margin = new Thickness(9,0,9,0);
        bar.HorizontalAlignment = HorizontalAlignment.Left;
        footer.Children.Add(new Viewbox { Child = bar, StretchDirection = StretchDirection.DownOnly,
            HorizontalAlignment = HorizontalAlignment.Left });
        DockPanel.SetDock(footer, Dock.Bottom);
        root.Children.Add(footer);
        DockPanel.SetDock(notice, Dock.Top);
        root.Children.Add(notice);
        previous = Add("←", "Previous page", () => Turn(-1));
        bar.Children.Add(position);
        next = Add("→", "Next page", () => Turn(1));
        minus = Add("−", "Zoom out", () => Scale(-1));
        fit = Add("100 %", "Fit to window", () => Scale(0));
        plus = Add("+", "Zoom in", () => Scale(1));
        boxes = Add("Boxes", null, delegate {
            showBoxes = !showBoxes;
            boxes.Foreground = showBoxes ? accent : WindowColors.Text;
            guides.Show(sheet,showBoxes);
        });
        boxes.FontWeight = FontWeights.SemiBold;
        boxes.Foreground = accent;
        layers = Add("Layers", "", delegate {
            sidebar.Visibility = sidebar.IsVisible ? Visibility.Collapsed : Visibility.Visible;
            LayoutPanels();
        });
        layers.Foreground = accent;
        layers.FontWeight = FontWeights.SemiBold;
        switchMode = Add("Embedded PDF", "", delegate {
            Navigate(path, source.Native);
        });
        related = Add("Related PDF", "", delegate {
            Navigate(path == files.Current ? source.RelatedPdf : files.Current);
        });
        report = new PdfChecks(meter,i => { if (!loading && source != null && i < source.Count) Load(i,zoom,bits); });
        report.SheetChanged += data => {
            sheet = data;
            guides.Show(data,showBoxes);
        };
        DockPanel.SetDock(right,Dock.Right);
        root.Children.Add(right);
        right.RowDefinitions.Add(new RowDefinition());
        right.RowDefinitions.Add(new RowDefinition());
        right.Children.Add(sidebar);
        Grid.SetRow(report,1);
        right.Children.Add(report);
        SizeChanged += delegate { LayoutPanels(); };
        DockPanel.SetDock(heading, Dock.Top);
        sidebar.Children.Add(heading);
        sidebar.Children.Add(new ScrollViewer { Content = checks, VerticalScrollBarVisibility = ScrollBarVisibility.Auto });
        var main = new Grid { Margin = new Thickness(10), Background = Brushes.Transparent };
        root.Children.Add(main);
        main.Children.Add(canvas);
        main.Children.Add(message);
        surface.Children.Add(image);
        var lines = new Image { IsHitTestVisible = false, Stretch = Stretch.Fill,
            Visibility = Visibility.Collapsed, Margin = new Thickness(PageGuides.Gutter,PageGuides.Gutter,0,0) };
        meter.LinesChanged += bitmap => lines.Source = bitmap;
        report.HighlightLines += show => lines.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        surface.Children.Add(lines);
        surface.Children.Add(guides);
        canvas.Content = surface;
        canvas.SizeChanged += delegate { SizeImage(); };
        canvas.ScrollChanged += delegate { meter.Refresh(); };
        RenderOptions.SetBitmapScalingMode(image, BitmapScalingMode.HighQuality);
        PreviewKeyDown += OnKey;
        PreviewMouseWheel += (s,e) => {
            if (Keyboard.Modifiers == ModifierKeys.Control) {
                e.Handled = true;
                Scale(Math.Sign(e.Delta));
            } else if (Keyboard.Modifiers == ModifierKeys.None && main.IsMouseOver &&
                       source != null && source.IsPdf && source.Count > 1) {
                e.Handled = true;
                Wheel(e.Delta);
            }
        };
        Closing += delegate { if (active == this) active = null; };
        Closed += delegate {
            meter.Reset();
            cancellation.Cancel();
            files.Dispose();
            if (!loading && source != null) source.Dispose();
        };
    }

    Button Add(string text, string hint, Action action)
    {
        var b = new Button { Content = text, ToolTip = String.IsNullOrEmpty(hint) ? null : hint, Height = 30, MinWidth = 32,
            Foreground = WindowColors.Text, Background = WindowColors.Background, BorderBrush = WindowColors.Rule, Padding = new Thickness(8,0,8,0),
            Margin = new Thickness(3,0,3,0), Focusable = false };
        b.Click += delegate { action(); };
        bar.Children.Add(b);
        return b;
    }

    void SizeImage()
    {
        var bitmap = image.Source as BitmapSource;
        if (bitmap == null) return;
        bool fitPage = zoom == 1;
        canvas.HorizontalScrollBarVisibility = canvas.VerticalScrollBarVisibility =
            fitPage ? ScrollBarVisibility.Disabled : ScrollBarVisibility.Auto;
        double gutter = image.Margin.Left;
        double factor = Math.Min((canvas.ActualWidth-gutter-1) / bitmap.PixelWidth,
            (canvas.ActualHeight-gutter-1) / bitmap.PixelHeight);
        surface.Width = Math.Max(1,Math.Floor(bitmap.PixelWidth * factor * zoom)) + gutter;
        surface.Height = Math.Max(1,Math.Floor(bitmap.PixelHeight * factor * zoom)) + gutter;
    }

    void LayoutPanels()
    {
        bool show = pdfFile || layoutFile;
        bool hasLayers = sidebar.Visibility == Visibility.Visible;
        right.Visibility = show || hasLayers ? Visibility.Visible : Visibility.Collapsed;
        right.Width = show ? Math.Min(388, Math.Max(275, ActualWidth*0.36)) : 218;
        right.RowDefinitions[0].Height = new GridLength(hasLayers ? 1 : 0,GridUnitType.Star);
        right.RowDefinitions[1].Height = new GridLength(show ? 3 : 0,GridUnitType.Star);
        report.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        compact.Visibility = show ? Visibility.Collapsed : Visibility.Visible;
        compact.MaxWidth = ActualWidth*0.46;
    }

    void Navigate(string file, bool alternateMode = false)
    {
        if (file == null) return;
        if (loading) { pending = file; cancellation.Cancel(); return; }
        cancellation.Dispose();
        cancellation = new CancellationTokenSource();
        alternate = alternateMode;
        notice.Visibility = Visibility.Collapsed;
        if (source != null) source.Dispose();
        source = null;
        path = file;
        page = 0;
        wheelDelta = requestedPage = 0;
        zoom = 1;
        bits = null;
        image.Source = null;
        meter.Reset();
        checks.Children.Clear();
        Title = Path.GetFileName(path) + "  ·  Iksap";
        bar.Visibility = sidebar.Visibility = Visibility.Collapsed;
        pdfFile = String.Equals(Path.GetExtension(file),".pdf",StringComparison.OrdinalIgnoreCase);
        string ext = Path.GetExtension(file).ToLowerInvariant();
        layoutFile = ext == ".ai" || ext == ".ait" || ext == ".indd" || ext == ".indt";
        image.Margin = pdfFile || layoutFile ? new Thickness(PageGuides.Gutter,PageGuides.Gutter,0,0) : new Thickness(0);
        LayoutPanels();
        report.Start(pdfFile ? file : null,PpiLimit,cancellation.Token);
        message.Text = "Opening…";
        message.Visibility = Visibility.Visible;
        Load(0, 1, null);
    }

    void Controls()
    {
        bool ready = image.Source != null;
        int count = source == null ? 0 : source.Count;
        bool multiple = ready && count > 1;
        previous.Visibility = next.Visibility = position.Visibility = multiple ? Visibility.Visible : Visibility.Collapsed;
        position.Text = String.Format("  {0} / {1}  ", page+1, count);
        previous.IsEnabled = page > 0;
        next.IsEnabled = page+1 < count;
        minus.Visibility = fit.Visibility = plus.Visibility = ready ? Visibility.Visible : Visibility.Collapsed;
        minus.IsEnabled = zoom > 1;
        plus.IsEnabled = zoom < 4;
        fit.Content = String.Format("{0:0} %", zoom*100);
        layers.Visibility = ready && source.Layers.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        boxes.Visibility = ready && source.IsPdf ? Visibility.Visible : Visibility.Collapsed;
        var sibling = source == null ? null : source.RelatedPdf;
        related.Visibility = path != files.Current || sibling != null ? Visibility.Visible : Visibility.Collapsed;
        related.Content = path == files.Current ? "Related PDF" : "Back to layout";
        related.ToolTip = path == files.Current ? sibling : files.Current;
        bar.Visibility = Visibility.Visible;
        switchMode.Visibility = source != null && source.CanSwitch ? Visibility.Visible : Visibility.Collapsed;
        bool layout = source != null && source.IsLayout;
        switchMode.Content = layout ? (alternate ? "Pages" : "Thumbnails") :
            (alternate ? "Back to AI" : "Embedded PDF");
        notice.Text = source == null ? "" : source.Notice;
        notice.ToolTip = source == null || String.IsNullOrEmpty(source.Details) ? null : source.Details;
        notice.Visibility = String.IsNullOrEmpty(notice.Text) ? Visibility.Collapsed : Visibility.Visible;
        if (!ready) { if (layoutFile) report.Unavailable(); return; }
        if (source.IsPdf) report.ShowPage(page,count);
        else if (layoutFile) report.ShowLayout(source,page,bits);
        heading.Text = layout ? "InDesign layers" : source.Native ? "Illustrator layers" : "PDF layers";
        string label = source.IsThumbnail ? "Thumbnail" : source.IsAI ? "Artboard" : "Page";
        string info = multiple ? String.Format("{0} {1} of {2}  ·  ", label, page+1, count) : "";
        if (layout && source.Native) {
            string name = source.BoardName(page);
            info = "INDD  ·  " + (String.IsNullOrEmpty(name) || name == (page+1).ToString() ? "" : name + "  ·  ") + info;
        } else if (source.Native) info = "AI  ·  " + source.BoardName(page) + "  ·  " + info;
        else if (source.IsAI && source.IsPdf) info = "Embedded PDF  ·  " + info;
        if (source.IsThumbnail) info += (multiple ? "No layers" : "Thumbnail only") + "  ·  ";
        if (source.IsPdf && source.Layers.Count == 0 && (source.IsAI || path != files.Current))
            info += source.LayersKnown ? "No PDF layers  ·  " : "Layer data unavailable  ·  ";
        Title = Path.GetFileName(path) + "  ·  " + info + "Iksap";
        for (int i = 0; i < source.Layers.Count; i++) {
            if (i < checks.Children.Count) {
                ((CheckBox)checks.Children[i]).IsChecked = bits[i] == '1';
                continue;
            }
            int index = i;
            var box = new CheckBox { Foreground = WindowColors.Text,
                Content = new TextBlock { Text = source.Layers[i], TextWrapping = TextWrapping.Wrap },
                Margin = new Thickness(0,6,0,6), IsChecked = bits[i] == '1'
            };
            box.Click += delegate {
                var state = bits.ToCharArray();
                state[index] = box.IsChecked == true ? '1' : '0';
                Load(page, zoom, new string(state));
            };
            checks.Children.Add(box);
        }
    }

    void ShowLoadingPreview(BitmapSource thumb)
    {
        Dispatcher.BeginInvoke(new Action(delegate {
            if (active != this || !loading || pending != null || source != null) return;
            image.Source = thumb;
            meter.Show(thumb,null,0,null,false);
            SizeImage();
            message.Visibility = Visibility.Collapsed;
            notice.Text = "Loading pages and layers…";
            notice.ToolTip = null;
            notice.Visibility = Visibility.Visible;
        }));
    }

    async void Load(int target, double scale, string state)
    {
        if (loading) return;
        loading = true;
        requestedPage = target;
        bar.IsEnabled = sidebar.IsEnabled = false;
        var doc = source;
        await slot.WaitAsync();
        try {
            if (active != this) return;
            BitmapSource result = await Task.Run(delegate {
                if (doc == null) doc = new PreviewSource(path, alternate, cancellation.Token, ShowLoadingPreview);
                return doc.Page(target, scale, state);
            });
            if (active != this || pending != null) return;
            if (source == null && layoutFile && doc.IsPdf)
                report.Start(path,PpiLimit,cancellation.Token);
            if (target != page || image.Source == null || scale == 1) canvas.ScrollToHome();
            bool samePage = source != null && target == page && state == bits && image.Source != null;
            page = target;
            zoom = scale;
            bits = state ?? doc.Initial;
            image.Source = result;
            meter.Show(result,doc.IsPdf ? path : null,page,bits,samePage,doc.ColorMode);
            SizeImage();
            message.Visibility = Visibility.Collapsed;
        } catch (Exception err) {
            if (active != this) return;
            requestedPage = page;
            if (source == null) image.Source = null;
            message.Text = err is Render.NoPreview ? "Embedded preview unavailable" :
                err is FileNotFoundException ? "File not found" :
                state != bits ? "Could not change layer visibility" : "Unable to display this file or page";
            message.Visibility = Visibility.Visible;
        } finally {
            slot.Release();
            loading = false;
            if (active == this && pending != null) {
                if (doc != null) doc.Dispose();
                source = null;
                string file = pending;
                pending = null;
                Navigate(file);
            } else if (active == this) {
                source = doc;
                Controls();
                bar.IsEnabled = sidebar.IsEnabled = true;
                if (requestedPage != page && source != null) Load(requestedPage,zoom,bits);
            } else if (doc != null) doc.Dispose();
        }
    }

    void Scale(int step)
    {
        if (loading || image.Source == null) return;
        double scale = step == 0 ? 1 : Math.Min(4, Math.Max(1, zoom + step * 0.5));
        if (scale == zoom) return;
        if ((source.Native || source.IsPdf) && Math.Min(2, scale) != Math.Min(2, zoom)) Load(page, scale, bits);
        else { zoom = scale; SizeImage(); Controls(); }
    }

    void Wheel(int delta)
    {
        if (Math.Sign(delta) != Math.Sign(wheelDelta)) wheelDelta = 0;
        wheelDelta += delta;
        int steps = wheelDelta / 120;
        wheelDelta %= 120;
        if (steps != 0) Turn(-steps);
    }

    void Turn(int step)
    {
        if (source == null || source.Count < 2 || pending != null) return;
        requestedPage = Math.Max(0,Math.Min(source.Count-1,requestedPage+step));
        if (!loading && requestedPage != page) Load(requestedPage,zoom,bits);
    }

    void OnKey(object sender, KeyEventArgs e)
    {
        switch (e.Key) {
            case Key.Space: if (!e.IsRepeat) Close(); break;
            case Key.Down: case Key.Up:
                if (!e.IsRepeat) Navigate(files.Move(e.Key == Key.Down ? 1 : -1));
                break;
            case Key.Right: Turn(1); break;
            case Key.Left: Turn(-1); break;
            case Key.Add: case Key.OemPlus: Scale(1); break;
            case Key.Subtract: case Key.OemMinus: Scale(-1); break;
            default: return;
        }
        e.Handled = true;
    }
}
