using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Windows;

// Keep Explorer's ordered shell view on the STA thread. Rust owns the document window.
sealed class Preview
{
    static Preview active;
    internal static int PpiLimit = 300;
    internal static Action<string> CopyReady;
    readonly Explorer.Listing files;
    readonly Process child;
    readonly StreamWriter input;

    Preview(Explorer.Listing selection)
    {
        files = selection;
        var start = new ProcessStartInfo(Render.Iksap,
            "--explorer-viewer " + PpiLimit + " \"" + files.Current + "\"") {
            UseShellExecute = false, RedirectStandardInput = true, RedirectStandardOutput = true,
            CreateNoWindow = true, StandardOutputEncoding = Encoding.UTF8
        };
        var dispatcher = Application.Current.Dispatcher;
        child = Process.Start(start);
        input = new StreamWriter(child.StandardInput.BaseStream,new UTF8Encoding(false)) { AutoFlush = true };
        child.OutputDataReceived += (sender,ev) => dispatcher.BeginInvoke(new Action(delegate {
            if (ev.Data == null) {
                if (active == this) active = null;
                files.Dispose();
                child.Dispose();
            } else if (ev.Data.StartsWith("copy\t",StringComparison.Ordinal)) {
                CopyReady(ev.Data);
            } else if (active == this && (ev.Data == "up" || ev.Data == "down")) {
                string file = files.Move(ev.Data == "up" ? -1 : 1);
                if (file != null) Send(file);
            }
        }));
        child.BeginOutputReadLine();
    }

    void Send(string value)
    {
        try { input.WriteLine(value); }
        catch (IOException) {}
        catch (ObjectDisposedException) {}
    }

    public static bool CloseActive()
    {
        if (active == null) return false;
        var old = active;
        active = null;
        if (old.child.HasExited) return false;
        old.Send("");
        return true;
    }

    public static void Open(Explorer.Listing selection)
    {
        try { active = new Preview(selection); }
        catch (Exception) { selection.Dispose(); }
    }
}
