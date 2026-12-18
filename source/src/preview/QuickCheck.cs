using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Threading;

// В кеше только текст и цвет, без самих PDF.
sealed class QuickCheck : IDisposable
{
    internal sealed class Item
    {
        public string Path, Stamp, Note = "Checking…";
        public Rect Bounds;
        public int State;
    }

    sealed class Selection
    {
        public IntPtr List;
        public Rect Area;
        public Dictionary<string,Item> Files = new Dictionary<string,Item>();
    }

    static string Stamp(string path)
    {
        try {
            var info = new FileInfo(path);
            return info.LastWriteTimeUtc.Ticks + "/" + info.Length;
        } catch (IOException) { return null; }
          catch (UnauthorizedAccessException) { return null; }
    }

    // Запросы к Проводнику выполняются вне потока значка трея и просмотра по пробелу.
    sealed class Reader
    {
        AutomationElement list;
        IntPtr handle;
        string[] selection;
        Dictionary<string,Item> paths;
        readonly Stopwatch age = new Stopwatch();

        public Selection Read(IntPtr frame, IntPtr view)
        {
            if (handle != view || list == null) {
                handle = view;
                paths = null;
                list = AutomationElement.FromHandle(view).FindFirst(TreeScope.Descendants,
                    new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.List));
            }
            if (list == null) return null;
            var pattern = (SelectionPattern)list.GetCurrentPattern(SelectionPattern.Pattern);
            var rows = pattern.Current.GetSelection();
            if (rows.Length == 0 && (paths == null || paths.Count == 0)) { paths = null; return null; }
            var keys = rows.Select(r => r.Current.Name).ToArray();
            var ids = rows.Select((r,i) => r.Current.AutomationId + "/" + keys[i]).ToArray();
            if (paths == null || !ids.SequenceEqual(selection) || age.ElapsedMilliseconds >= 1000) {
                var files = Explorer.SelectedPdfs(frame, view);
                var next = new Dictionary<string,Item>();
                foreach (var pair in files) {
                    if (pair.Value != null)
                        next[pair.Key] = new Item { Path = pair.Value, Stamp = Stamp(pair.Value) };
                }
                paths = next;
                selection = ids;
                age.Restart();
            }
            if (paths.Count == 0) return null;
            var result = new Selection { List = view, Area = list.Current.BoundingRectangle };
            var header = list.FindFirst(TreeScope.Children,
                new PropertyCondition(AutomationElement.ControlTypeProperty,ControlType.Header));
            if (header != null) {
                var bottom = header.Current.BoundingRectangle.Bottom;
                if (bottom > result.Area.Top && bottom < result.Area.Bottom)
                    result.Area = new Rect(result.Area.Left,bottom,result.Area.Width,result.Area.Bottom-bottom);
            }
            // Проводник виртуализирует список. UI Automation видит только часть
            // выделения, а SelectedItems содержит также PDF за границами окна.
            foreach (var item in paths.Values)
                result.Files[item.Path] = new Item { Path = item.Path, Stamp = item.Stamp, Bounds = Rect.Empty };
            for (int i = 0; i < rows.Length; i++) {
                Item item;
                if (paths.TryGetValue(keys[i], out item))
                    result.Files[item.Path].Bounds = rows[i].Current.BoundingRectangle;
            }
            return result.Files.Count == 0 ? null : result;
        }
    }

    int limit;
    public void SetLimit(int value)
    {
        Clear();
        cache.Clear();
        limit = value;
    }
    readonly DispatcherTimer timer = new DispatcherTimer();
    readonly SelectionHighlight highlight = new SelectionHighlight();
    readonly Dictionary<string,Item> cache = new Dictionary<string,Item>();
    readonly Stopwatch stable = new Stopwatch(), reading = new Stopwatch();
    Reader reader = new Reader();
    readonly Dispatcher worker;
    Selection current;
    bool busy, enabled, disposed;
    CancellationTokenSource cancel;
    Item working;

    public QuickCheck(int threshold)
    {
        limit = threshold;
        // IShellBrowser.GetWindow требует STA. У этого потока своя очередь сообщений,
        // чтобы медленная папка не блокировала ни трей, ни просмотр по пробелу.
        var ready = new TaskCompletionSource<Dispatcher>();
        var thread = new Thread(delegate() {
            ready.SetResult(Dispatcher.CurrentDispatcher);
            Dispatcher.Run();
        }) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        worker = ready.Task.Result;
        timer.Interval = TimeSpan.FromMilliseconds(85);
        timer.Tick += Tick;
    }

    public bool Enabled {
        get { return enabled; }
        set {
            enabled = value;
            if (enabled) timer.Start();
            else { timer.Stop(); Clear(); }
        }
    }

    void Clear()
    {
        highlight.Hide();
        current = null;
        if (cancel != null) cancel.Cancel();
    }

    async void Tick(object sender, EventArgs e)
    {
        IntPtr frame;
        var view = Explorer.ActiveList(out frame);
        if (view == IntPtr.Zero || (current != null && current.List != view)) {
            if (current != null) reader = new Reader();
            Clear();
        }
        if (view == IntPtr.Zero) return;
        if (busy) {
            if (reading.ElapsedMilliseconds > 450) highlight.Hide();
            return;
        }
        busy = true;
        reading.Restart();
        try {
            var next = await worker.InvokeAsync(() => reader.Read(frame,view));
            if (disposed || !enabled || next == null || Explorer.ActiveList(out frame) != view) {
                Clear();
                return;
            }
            if (current == null || current.Files.Count != next.Files.Count ||
                !next.Files.Keys.All(current.Files.ContainsKey)) stable.Restart();
            foreach (var item in next.Files.Values) {
                Item old;
                if ((current != null && current.Files.TryGetValue(item.Path,out old) && old.State != 0 &&
                        old.Stamp == item.Stamp) ||
                    (item.Stamp != null && cache.TryGetValue(item.Path,out old) && old.Stamp == item.Stamp)) {
                    item.State = old.State;
                    item.Note = old.Note;
                }
            }
            current = next;
            if (working != null && !Selected(working)) cancel.Cancel();
            highlight.Draw(view,next.Area,next.Files.Values);
            if (working == null && stable.ElapsedMilliseconds >= 80 &&
                next.Files.Values.Any(x => x.State == 0)) Check(next);
        } catch (Exception) {
            // Вкладка закрылась или Проводник перестроил список во время чтения.
            reader = new Reader();
            Clear();
        } finally { busy = false; }
    }

    bool Selected(Item item)
    {
        Item match;
        return current != null && current.Files.TryGetValue(item.Path,out match) && match.Stamp == item.Stamp;
    }

    async void Check(Selection selection)
    {
        cancel = new CancellationTokenSource();
        var token = cancel.Token;
        var threshold = limit;
        try {
            using (var session = new ScanSession())
            foreach (var item in selection.Files.Values.Where(x => x.State == 0)
                .OrderByDescending(x => x.Bounds.IntersectsWith(selection.Area))) {
                if (token.IsCancellationRequested || !Selected(item)) break;
                working = item;
                var result = await Task.Run(() => session.Scan(item.Path,threshold,token));
                if (token.IsCancellationRequested || !Selected(item)) break;
                if (result.Stamp != null && item.Stamp != result.Stamp) continue;
                var active = current.Files[item.Path];
                active.State = result.State;
                active.Note = result.Note;
                if (active.Stamp != null && result.Stamp == active.Stamp) {
                    if (cache.Count >= 512) cache.Remove(cache.Keys.First());
                    cache[item.Path] = active;
                }
            }
        } finally {
            cancel.Dispose();
            cancel = null;
            working = null;
        }
    }

    // Читаем ответ построчно, чтобы не хранить вторую копию отчёта большого документа.
    internal static T Run<T>(string path, int limit, CancellationToken token, Func<StreamReader,T> read)
    {
        token.ThrowIfCancellationRequested();
        var start = new ProcessStartInfo(Render.Iksap, "--preview-check " + limit + " \"" + path + "\"") {
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, StandardOutputEncoding = Encoding.UTF8
        };
        using (var p = Process.Start(start))
            return Timed(p,token,delegate {
                var result = read(p.StandardOutput);
                p.WaitForExit();
                if (p.ExitCode != 0) throw new InvalidDataException();
                return result;
            });
    }

    static T Timed<T>(Process p, CancellationToken token, Func<T> read)
    {
        using (var timeout = CancellationTokenSource.CreateLinkedTokenSource(token))
        using (timeout.Token.Register(delegate { try { if (!p.HasExited) p.Kill(); } catch (Exception) {} })) {
            timeout.CancelAfter(90000);
            try {
                return read();
            } catch {
                token.ThrowIfCancellationRequested();
                if (timeout.IsCancellationRequested) throw new TimeoutException();
                timeout.Cancel();
                throw;
            }
        }
    }

    // One isolated analyzer per selection. Never keep a PDF or a worker after the batch.
    internal sealed class ScanSession : IDisposable
    {
        Process process;
        public void Dispose()
        {
            if (process == null) return;
            try { process.StandardInput.Close(); } catch (IOException) { }
            process.Dispose();
            process = null;
        }

        internal Item Scan(string path, int limit, CancellationToken token)
        {
            var result = new Item { State = 3, Note = "PDF preflight failed" };
            try {
                token.ThrowIfCancellationRequested();
                if (process == null) process = Process.Start(new ProcessStartInfo(Render.Iksap,"--quick-batch") {
                    UseShellExecute = false, CreateNoWindow = true,
                    RedirectStandardInput = true, RedirectStandardOutput = true
                });
                var text = Timed(process,token,delegate {
                    var request = Encoding.UTF8.GetBytes(limit + "\t" + path + "\n");
                    var input = process.StandardInput.BaseStream;
                    input.Write(request,0,request.Length);
                    input.Flush();
                    using (var reader = new BinaryReader(process.StandardOutput.BaseStream,Encoding.UTF8,true)) {
                        int length = reader.ReadInt32();
                        if (length < 2 || length > 65536) throw new InvalidDataException();
                        var bytes = reader.ReadBytes(length);
                        if (bytes.Length != length) throw new EndOfStreamException();
                        return Encoding.UTF8.GetString(bytes);
                    }
                });
                if (text[0] < '1' || text[0] > '3' || text[1] != '\n') throw new InvalidDataException();
                result.State = text[0] - '0';
                result.Note = text.Substring(2).Trim();
                result.Stamp = Stamp(path);
            } catch (Exception e) {
                Dispose();
                if (e is TimeoutException) result.Note = "Preflight timed out after 90 seconds";
            }
            return result;
        }
    }

    public void Dispose()
    {
        disposed = true;
        Enabled = false;
        worker.BeginInvokeShutdown(DispatcherPriority.Send);
        highlight.Dispose();
    }
}
