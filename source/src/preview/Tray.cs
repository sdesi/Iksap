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
        if (args.Length == 3 && args[0] == "--page") {
            try {
                int count;
                var page = Render.Read(args[2],int.Parse(args[1]),out count);
                var bitmap = new System.Windows.Media.Imaging.FormatConvertedBitmap(page,
                    System.Windows.Media.PixelFormats.Pbgra32,null,0);
                int w = bitmap.PixelWidth, h = bitmap.PixelHeight;
                if (w < 1 || h < 1 || w > 2400 || h > 2400) return 1;
                int stride = w*4;
                var pixels = new byte[stride*Math.Min(64,h)];
                using (var output = new BinaryWriter(Console.OpenStandardOutput())) {
                    output.Write(w);
                    output.Write(h);
                    for (int y = 0; y < h; y += 64) {
                        int rows = Math.Min(64,h-y);
                        bitmap.CopyPixels(new Int32Rect(0,y,w,rows),pixels,stride,0);
                        output.Write(pixels,0,rows*stride);
                    }
                }
                return 0;
            } catch (Exception) { return 1; }
        }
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
                using (var explorer = new Explorer(Preview.Open))
                using (var check = new QuickCheck(limit))
                using (var restore = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\IksapRestore-" + id))
                using (var stop = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\IksapClose-" + id)) {
                    var handle = SendMessage(iksap, 0x7f, (IntPtr)1, IntPtr.Zero); // WM_GETICON
                    icon.Icon = handle == IntPtr.Zero ? SystemIcons.Application : (Icon)Icon.FromHandle(handle).Clone();
                    icon.Text = "Iksap";
                    icon.ContextMenuStrip = menu;
                    check.Enabled = true;
                    menu.Items.Add("Open Iksap", null, delegate { show(); });
                    menu.Items.Add("Exit", null, delegate { app.Shutdown(); });
                    icon.MouseClick += (s,e) => { if (e.Button == Forms.MouseButtons.Left) show(); };
                    var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
                    timer.Tick += delegate {
                        if (parent.HasExited || stop.WaitOne(0)) { app.Shutdown(); return; }
                        if (restore.WaitOne(0)) show();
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
                    timer.Stop();
                    icon.Visible = false;
                }
                return 0;
            } catch (Exception) { return 1; }
        }
    }
}
