using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Media.Imaging;

// Один локальный процесс на документ. Обмен JSON-RPC через стандартные потоки.
// Разрешены чтение из папки макета и запись в отдельный временный каталог.
abstract class CraftEngine : IDisposable
{
    internal class Box {
        public double x { get; set; }
        public double y { get; set; }
        public double width { get; set; }
        public double height { get; set; }
        public string name { get; set; }
        public Rect Area { get { return new Rect(x,y,width,height); } }
    }
    internal class Layer {
        public long id { get; set; }
        public long[] path { get; set; }
        public string name { get; set; }
        public bool visible { get; set; }
        public bool? printable { get; set; }
        public Box bounds { get; set; }
    }
    class Content { public string text { get; set; } }
    class Response {
        public Content[] content { get; set; }
        public bool isError { get; set; }
    }
    class Reply { public Response result { get; set; } }

    static readonly Dictionary<string,DateTime> verified = new Dictionary<string,DateTime>();
    protected readonly string folder = Path.Combine(Path.GetTempPath(), "Iksap-" + Guid.NewGuid().ToString("N"));
    readonly JavaScriptSerializer json = new JavaScriptSerializer { MaxJsonLength = 16777216 };
    readonly CancellationToken cancel;
    Process process;
    StreamWriter input;
    CancellationTokenRegistration registration;
    int serial;
    public string Notice { get; protected set; }
    public string Details { get; protected set; }
    public Box[] Boards { get; protected set; }
    public Layer[] Layers { get; protected set; }
    public string Initial { get; private set; }
    protected void RememberVisibility()
    {
        Initial = new string(Layers.Select(l => l.visible ? '1' : '0').ToArray());
    }

    protected CraftEngine(CancellationToken token) { cancel = token; }

    internal static string ToolPath(string app, string version, string file)
    {
        var root = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var path = Path.Combine(root,"Iksap",app,version,file);
        // Existing installations keep their verified binaries without duplicating them.
        return File.Exists(path) ? path : Path.Combine(root,"TrimBox",app,version,file);
    }

    internal static void CheckProgram(string program, string digest)
    {
        var file = new FileInfo(program);
        if (!file.Exists) throw new FileNotFoundException();
        DateTime stamp;
        lock (verified) {
            if (verified.TryGetValue(program,out stamp) && stamp == file.LastWriteTimeUtc) return;
        }
        using (var stream = file.OpenRead())
        using (var sha = SHA256.Create()) {
            if (BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "") != digest)
                throw new InvalidDataException();
        }
        lock (verified) verified[program] = file.LastWriteTimeUtc;
    }

    protected void Start(string file, string app, string version, string digest, string args)
    {
        var program = ToolPath(app,version,app.ToLowerInvariant() + "-cli.exe");
        CheckProgram(program,digest);
        cancel.ThrowIfCancellationRequested();
        Directory.CreateDirectory(folder);
        var parent = Path.GetDirectoryName(file).Replace('\\','/');
        var start = new ProcessStartInfo(program,
            args + " --automation-read-root \"" + parent +
            "\" --automation-read-root \"" + folder + "\" --automation-write-root \"" + folder + "\"") {
            WorkingDirectory = Path.GetDirectoryName(program), UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, StandardOutputEncoding = Encoding.UTF8
        };
        if (app == "VectorCraft") start.EnvironmentVariables["VECTORCRAFT_NO_PREFS"] = "1";
        process = Process.Start(start);
        registration = cancel.Register(Stop);
        input = new StreamWriter(process.StandardInput.BaseStream, new UTF8Encoding(false)) { AutoFlush = true };
        Request("initialize", new { protocolVersion = "2024-11-05", capabilities = new {},
            clientInfo = new { name = "Iksap", version = "0.2" } });
        input.WriteLine("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}");
    }

    Response Request(string method, object parameters)
    {
        cancel.ThrowIfCancellationRequested();
        using (var timer = new Timer(delegate { Stop(); }, null, 30000, Timeout.Infinite)) {
            input.WriteLine(json.Serialize(new { jsonrpc = "2.0", id = ++serial, method, @params = parameters }));
            var line = process.StandardOutput.ReadLine();
            if (line == null) throw new EndOfStreamException();
            var reply = json.Deserialize<Reply>(line);
            if (reply.result == null) throw new InvalidDataException();
            return reply.result;
        }
    }

    protected T Tool<T>(string name, object arguments) where T : class
    {
        var result = Request("tools/call", new { name, arguments });
        if (result.content == null || result.content.Length == 0) throw new InvalidDataException();
        var text = result.content[0].text;
        if (result.isError) throw new InvalidDataException(text);
        return text == "null" ? null : json.Deserialize<T>(text);
    }

    protected abstract void SetLayer(long id, bool visible);
    protected abstract void Export(string path, int index, double scale, Rect bounds);
    protected virtual Rect Bounds(int index) { return Boards[index].Area; }

    public BitmapSource Page(int index, double zoom, string bits)
    {
        bits = bits ?? Initial;
        if (bits.Length != Layers.Length) throw new InvalidDataException();
        for (int i = 0; i < Layers.Length; i++) {
            var layer = Layers[i];
            bool visible = bits[i] == '1';
            if (layer.visible == visible) continue;
            SetLayer(layer.id, visible);
            layer.visible = visible;
        }
        var bounds = Bounds(index);
        var edge = Math.Min(4800, 2400 * zoom);
        var scale = Math.Min(64, edge / Math.Max(bounds.Width, bounds.Height));
        if (scale < 0.01) throw new InvalidDataException();
        var path = Path.Combine(folder, "view.png");
        try {
            Export(path,index,scale,bounds);
            using (var stream = File.OpenRead(path)) return Render.Decode(stream, (int)edge);
        } finally { Remove(path); }
    }

    static void Remove(string file)
    {
        try { File.Delete(file); }
        catch (IOException) {}
        catch (UnauthorizedAccessException) {}
    }

    void Stop()
    {
        var running = process;
        try { if (running != null && !running.HasExited) running.Kill(); }
        catch (InvalidOperationException) {}
        catch (System.ComponentModel.Win32Exception) {}
    }

    public void Dispose()
    {
        registration.Dispose();
        if (process != null) {
            Stop();
            // Kill асинхронный. До выхода дочерний процесс может удерживать файлы.
            process.WaitForExit(500);
            try {
                if (input != null) input.Dispose();
                process.StandardOutput.Dispose();
            } catch (IOException) {}
            process.Dispose();
            process = null;
        }
        Remove(Path.Combine(folder,"retry.ai"));
        Remove(Path.Combine(folder,"view.png"));
        try { Directory.Delete(folder); }
        catch (IOException) {}
        catch (UnauthorizedAccessException) {}
    }
}
