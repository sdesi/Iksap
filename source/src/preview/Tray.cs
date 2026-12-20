using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Threading;
using Forms = System.Windows.Forms;

static class Tray
{
    [DllImport("user32")] static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern IntPtr GetProp(IntPtr hwnd, string key);
    [DllImport("user32")] static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32")] static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32")] static extern bool SetProcessDPIAware();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);

    [STAThread]
    static int Main(string[] args)
    {
        return args.Length > 0 && args[0].StartsWith("--", StringComparison.Ordinal)
            ? Worker(args) : RunTray(args);
    }

    // Keep the Explorer hook, tray, and dispatcher out of decoder processes.
    static int Worker(string[] args)
    {
        if ((args.Length == 4 || args.Length == 7) && args[0] == "--smart") {
            try {
                SmartPsd.Export(args);
                return 0;
            } catch (Exception ex) {
                using (var output = new StreamWriter(Console.OpenStandardOutput(),new System.Text.UTF8Encoding(false)))
                    output.Write(ex.Message);
                return 1;
            }
        }
        if (args.Length == 3 && args[0] == "--raster-info") {
            using (var input = new StreamReader(Console.OpenStandardInput(), System.Text.Encoding.UTF8))
            using (var output = new StreamWriter(Console.OpenStandardOutput(), new System.Text.UTF8Encoding(false))) {
                output.AutoFlush = true;
                for (string file = args[2]; file != null; file = input.ReadLine()) {
                    try { output.WriteLine(Render.RasterInfo(file)); }
                    catch (Exception) { output.WriteLine("Error"); }
                }
            }
            return 0;
        }
        if (args.Length == 8 && args[0] == "--highlight") {
            try {
                using (var cancel = new CancellationTokenSource()) {
                    ThreadPool.QueueUserWorkItem(delegate {
                        try { Console.OpenStandardInput().ReadByte(); cancel.Cancel(); } catch (Exception) {}
                    });
                    var img = RgbMask.Highlight(args[2],int.Parse(args[3]),args[4],args[5],uint.Parse(args[6]),args[7],cancel.Token);
                    using (var output = new BinaryWriter(Console.OpenStandardOutput())) WriteBitmap(img,output);
                }
                return 0;
            } catch (Exception) { return 1; }
        }
        if (args.Length == 4 && (args[0] == "--inks" || args[0] == "--spots")) {
            try {
                var cancel = new CancellationTokenSource();
                // Closing the parent pipe cancels work for a page no longer in view.
                ThreadPool.QueueUserWorkItem(delegate {
                    try { Console.OpenStandardInput().ReadByte(); } catch (IOException) {}
                    cancel.Cancel();
                });
                var map = args[0] == "--spots"
                    ? CmykMap.ReadSpots(args[3],int.Parse(args[1]),args[2],cancel.Token)
                    : CmykMap.Read(args[3],int.Parse(args[1]),args[2],cancel.Token);
                using (var output = new BinaryWriter(Console.OpenStandardOutput())) map.Write(output);
                return 0;
            } catch (Exception) { return 1; }
        }
        if (args.Length == 3 && (args[0] == "--design-info" || args[0] == "--design" ||
            args[0] == "--design-info-alt" || args[0] == "--design-alt")) {
            try {
                using (var parent = Process.GetProcessById(int.Parse(args[1]))) {
                    if (parent.ProcessName != "Iksap") return 1;
                    Render.Iksap = parent.MainModule.FileName;
                }
                using (var doc = new PreviewSource(args[2],args[0].EndsWith("-alt"),CancellationToken.None)) {
                    if (args[0].StartsWith("--design-info")) {
                        doc.WriteInfo();
                    } else {
                        using (var output = new BinaryWriter(Console.OpenStandardOutput())) {
                            string command;
                            while ((command = Console.ReadLine()) != null) {
                                var fields = command.Split('\t');
                                int index = int.Parse(fields[0]);
                                string bits = fields[1];
                                if ((bits.Length != 0 && bits.Length != doc.Layers.Count) || bits.Trim('0','1').Length != 0) return 1;
                                WriteBitmap(doc.Page(index,1,bits.Length == 0 ? null : bits),output);
                                output.Flush();
                            }
                        }
                    }
                }
                return 0;
            } catch (Exception) { return 1; }
        }
        if (args.Length == 2 && args[0] == "--tiles") {
            using (var parent = Process.GetProcessById(int.Parse(args[1]))) {
                if (parent.ProcessName != "Iksap") return 1;
                Render.Iksap = parent.MainModule.FileName;
            }
            Render.Tiles = true;
            using (var input = new StreamReader(Console.OpenStandardInput(), System.Text.Encoding.UTF8))
            using (var output = new BinaryWriter(Console.OpenStandardOutput())) {
                string request;
                while ((request = input.ReadLine()) != null) {
                    try {
                        var parts = request.Split('\t');
                        int count;
                        var page = Render.Read(parts[1], int.Parse(parts[0]), out count);
                        double scale = 224.0 / Math.Max(page.PixelWidth, page.PixelHeight);
                        if (scale < 1)
                            page = new System.Windows.Media.Imaging.TransformedBitmap(page,
                                new System.Windows.Media.ScaleTransform(scale, scale));
                        WriteBitmap(page, output);
                        output.Flush();
                    } catch (Exception) { return 1; }
                }
            }
            return 0;
        }
        if (args.Length == 3 && args[0] == "--page") {
            try {
                int count;
                var page = Render.Read(args[2],int.Parse(args[1]),out count);
                using (var output = new BinaryWriter(Console.OpenStandardOutput())) WriteBitmap(page,output);
                return 0;
            } catch (Exception) { return 1; }
        }
        return 1;
    }

    static int RunTray(string[] args)
    {
        int id, owner, limit;
        long hwnd;
        if (args.Length != 3 || !int.TryParse(args[0], out id) || !long.TryParse(args[1], out hwnd) ||
            !int.TryParse(args[2],out limit) || limit < 1 || limit > 2400) return 1;
        var iksap = new IntPtr(hwnd);
        if (GetWindowThreadProcessId(iksap, out owner) == 0 || owner != id) return 1;
        bool first;
        using (var mutex = new Mutex(true, @"Local\IksapQuickView", out first))
        using (var parent = Process.GetProcessById(id)) {
            if (!first) return 2;
            if (parent.ProcessName != "Iksap") return 1;
            Render.Iksap = parent.MainModule.FileName;
            Preview.PpiLimit = limit;
            SetProcessDPIAware();
            Action show = delegate {
                ShowWindowAsync(iksap, IsIconic(iksap) ? 9 : 5);
                SetForegroundWindow(iksap);
            };
            try {
                var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
                using (var icon = new Forms.NotifyIcon())
                using (var menu = new Forms.ContextMenuStrip())
                using (var imports = new StreamWriter(Console.OpenStandardOutput(),new System.Text.UTF8Encoding(false)))
                using (var explorer = new Explorer(delegate(Explorer.Listing selection) {
                    if (selection.Group == null) { Preview.Open(selection); return; }
                    // Send the whole selection to the existing parent, even for long lists.
                    using (selection) {
                        foreach (string file in selection.Group) imports.WriteLine(file);
                        imports.WriteLine();
                        imports.Flush();
                        show();
                    }
                }))
                using (var check = new QuickCheck(limit))
                using (var restore = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\IksapRestore-" + id))
                using (var reopen = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\IksapReopen"))
                using (var stop = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\IksapClose-" + id)) {
                    var handle = SendMessage(iksap, 0x7f, (IntPtr)1, IntPtr.Zero); // WM_GETICON
                    icon.Icon = handle == IntPtr.Zero ? Icon.ExtractAssociatedIcon(Forms.Application.ExecutablePath) : (Icon)Icon.FromHandle(handle).Clone();
                    icon.Text = "Iksap";
                    icon.ContextMenuStrip = menu;
                    check.Enabled = true;
                    Preview.CopyReady = delegate(string record) {
                        imports.WriteLine(record);
                        imports.Flush();
                        show();
                    };
                    menu.Items.Add("Open Iksap", null, delegate { show(); });
                    menu.Items.Add("Exit", null, delegate { app.Shutdown(); });
                    icon.MouseClick += (s,e) => { if (e.Button == Forms.MouseButtons.Left) show(); };
                    var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
                    timer.Tick += delegate {
                        if (parent.HasExited || stop.WaitOne(0)) { app.Shutdown(); return; }
                        if (restore.WaitOne(0) || reopen.WaitOne(0)) show();
                        int value = (int)GetProp(iksap,"Iksap.MinPpi");
                        if (value >= 1 && value <= 2400 && value != Preview.PpiLimit) {
                            Preview.PpiLimit = value;
                            check.SetLimit(value);
                        }
                        explorer.Refresh();
                    };
                    timer.Start();
                    icon.Visible = true;
                    app.Run();
                    Preview.CloseActive();
                    timer.Stop();
                    icon.Visible = false;
                }
                return 0;
            } catch (Exception) { return 1; }
        }
    }
    internal static void WriteBitmap(System.Windows.Media.Imaging.BitmapSource page, BinaryWriter output)
    {
        var bitmap = new System.Windows.Media.Imaging.FormatConvertedBitmap(page,
            System.Windows.Media.PixelFormats.Pbgra32,null,0);
        int w = bitmap.PixelWidth, h = bitmap.PixelHeight;
        if (w < 1 || h < 1 || w > 2400 || h > 2400) throw new InvalidDataException();
        int stride = w*4;
        var pixels = new byte[stride*Math.Min(64,h)];
        output.Write(w);
        output.Write(h);
        for (int y = 0; y < h; y += 64) {
            int rows = Math.Min(64,h-y);
            bitmap.CopyPixels(new Int32Rect(0,y,w,rows),pixels,stride,0);
            output.Write(pixels,0,rows*stride);
        }
    }
}
