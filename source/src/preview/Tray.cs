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
    [DllImport("user32")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32")] static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32")] static extern bool SetProcessDPIAware();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);

    [STAThread]
    static int Main(string[] args)
    {
        int id, owner, limit;
        long hwnd;
        if (args.Length != 3 || !int.TryParse(args[0], out id) || !long.TryParse(args[1], out hwnd) ||
            !int.TryParse(args[2],out limit) || limit < 1 || limit > 2400) return 1;
        var studio = new IntPtr(hwnd);
        if (GetWindowThreadProcessId(studio, out owner) == 0 || owner != id) return 1;
        bool first;
        using (var mutex = new Mutex(true, @"Local\TrimBoxStudioQuickView", out first))
        using (var parent = Process.GetProcessById(id)) {
            if (!first) return 2;
            if (parent.ProcessName != "TrimBox-Studio") return 1;
            Render.Studio = parent.MainModule.FileName;
            Preview.PpiLimit = limit;
            SetProcessDPIAware();
            bool exit = false;
            try {
                var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
                using (var icon = new Forms.NotifyIcon())
                using (var menu = new Forms.ContextMenuStrip())
                using (var explorer = new Explorer(Preview.Open))
                using (var check = new QuickCheck(limit))
                using (var restore = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\TrimBoxRestore-" + id))
                using (var stop = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\TrimBoxClose-" + id)) {
                    var handle = SendMessage(studio, 0x7f, (IntPtr)1, IntPtr.Zero); // WM_GETICON
                    icon.Icon = handle == IntPtr.Zero ? SystemIcons.Application : (Icon)Icon.FromHandle(handle).Clone();
                    icon.Text = "TrimBox Studio";
                    icon.ContextMenuStrip = menu;
                    menu.Items.Add("Open Studio", null, delegate { app.Shutdown(); });
                    var setting = Path.Combine(AppDomain.CurrentDomain.BaseDirectory,"quick-check.off");
                    var quick = new Forms.ToolStripMenuItem("Quick Preflight") {
                        CheckOnClick = true, Checked = !File.Exists(setting)
                    };
                    check.Enabled = quick.Checked;
                    quick.CheckedChanged += delegate {
                        check.Enabled = quick.Checked;
                        try {
                            if (quick.Checked) File.Delete(setting);
                            else File.WriteAllText(setting,"");
                        } catch (IOException) { }
                          catch (UnauthorizedAccessException) { }
                    };
                    menu.Items.Add(quick);
                    menu.Items.Add("Exit", null, delegate { exit = true; app.Shutdown(); });
                    icon.MouseClick += (s,e) => { if (e.Button == Forms.MouseButtons.Left) app.Shutdown(); };
                    var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
                    timer.Tick += delegate {
                        if (parent.HasExited || stop.WaitOne(0)) { exit = true; app.Shutdown(); }
                        else if (restore.WaitOne(0)) app.Shutdown();
                        else explorer.Refresh();
                    };
                    timer.Start();
                    icon.Visible = true;
                    ShowWindowAsync(studio, 0);
                    app.Run();
                    timer.Stop();
                    icon.Visible = false;
                }
                return 0;
            } catch (Exception) { return 1; }
            finally {
                if (!parent.HasExited) {
                    // Скрытая eframe не обрабатывает запрос закрытия до следующего кадра.
                    if (exit) {
                        ShowWindowAsync(studio, 4); // SW_SHOWNOACTIVATE
                        PostMessage(studio, 0x10, IntPtr.Zero, IntPtr.Zero);
                    }
                    else {
                        ShowWindowAsync(studio, 9);
                        SetForegroundWindow(studio);
                    }
                }
            }
        }
    }
}
