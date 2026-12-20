using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

// Пробел зарегистрирован только пока фокус в списке файлов. Не перехватываем
// ввод в поиске, адресной строке, переименовании или других приложениях.
sealed class Explorer : NativeWindow, IDisposable
{
    [StructLayout(LayoutKind.Sequential)]
    struct GuiInfo {
        public int size, flags;
        public IntPtr active, focus, capture, menu, move, caret;
        public int left, top, right, bottom;
    }

    delegate void WinEvent(IntPtr hook, uint type, IntPtr hwnd, int obj, int child, uint thread, uint time);
    [DllImport("user32")] static extern IntPtr SetWinEventHook(uint first, uint last, IntPtr dll, WinEvent callback, uint process, uint thread, uint flags);
    [DllImport("user32")] static extern bool UnhookWinEvent(IntPtr hook);
    [DllImport("user32")] static extern bool RegisterHotKey(IntPtr hwnd, int id, uint modifiers, uint key);
    [DllImport("user32")] static extern bool UnregisterHotKey(IntPtr hwnd, int id);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32")] static extern bool GetGUIThreadInfo(uint thread, ref GuiInfo info);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32")] static extern bool IsChild(IntPtr parent, IntPtr child);

    // QueryService(SID_STopLevelBrowser, IShellBrowser), первый метод IOleWindow.
    [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface Services {
        void QueryService(ref Guid service, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out Browser browser);
    }
    [ComImport, Guid("000214E2-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface Browser {
        void GetWindow(out IntPtr hwnd);
        void ContextSensitiveHelp(); void InsertMenusSB(); void SetMenuSB(); void RemoveMenusSB();
        void SetStatusTextSB(); void EnableModelessSB(); void TranslateAcceleratorSB();
        void BrowseObject(); void GetViewStateStream(); void GetControlWindow(); void SendControlMsg();
        void QueryActiveShellView([MarshalAs(UnmanagedType.IUnknown)] out object view);
    }

    // Методы без параметров оставляют места неиспользуемых методов в vtable COM.
    [ComImport, Guid("CDE725B0-CCC9-4519-917E-325D72FAB4CE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface FolderView {
        void GetCurrentViewMode(); void SetCurrentViewMode(); void GetFolder(); void Item(); void ItemCount();
        void Items(uint flags, ref Guid iid, out ShellItems items);
        void GetSelectionMarkedItem();
        void GetFocusedItem(out int index);
    }

    [ComImport, Guid("B63EA76D-1F85-456F-A19C-48159EFA858B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ShellItems {
        void BindToHandler(); void GetPropertyStore(); void GetPropertyDescriptionList(); void GetAttributes();
        void GetCount(out int count);
        void GetItemAt(int i, out ShellItem item);
    }

    [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ShellItem {
        void BindToHandler(); void GetParent();
        void GetDisplayName(uint flags, [MarshalAs(UnmanagedType.LPWStr)] out string path);
    }

    [DllImport("shlwapi", CharSet=CharSet.Unicode, ExactSpelling=true)]
    static extern int StrCmpLogicalW(string a, string b);

    internal sealed class Listing : IDisposable
    {
        public string Current { get; private set; }
        public List<string> Group { get; private set; }
        ShellItems items;
        int index, count;
        List<string> fallback;

        public Listing(string file) { Current = file; }
        public Listing(List<string> group) { Group = group; }

        public void Capture(object view)
        {
            var folder = (FolderView)view;
            var iid = typeof(ShellItems).GUID;
            folder.GetFocusedItem(out index);
            folder.Items(0x80000002, ref iid, out items); // SVGIO_ALLVIEW | SVGIO_FLAG_VIEWORDER
            items.GetCount(out count);
            if (index < 0 || index >= count || !String.Equals(Current, At(index), StringComparison.OrdinalIgnoreCase))
                Dispose();
        }

        string At(int i)
        {
            if (items == null) return fallback[i];
            ShellItem item = null;
            try {
                items.GetItemAt(i, out item);
                string path;
                item.GetDisplayName(0x80058000, out path); // SIGDN_FILESYSPATH
                return path;
            } catch (COMException) { return null; }
            finally { Release(item); }
        }

        public string Move(int step)
        {
            if (step != 1 && step != -1) return null;
            if (items == null && fallback == null) {
                try {
                    var files = new List<string>(Directory.GetFiles(Path.GetDirectoryName(Current)));
                    files.Sort(StrCmpLogicalW);
                    index = files.FindIndex(p => String.Equals(p, Current, StringComparison.OrdinalIgnoreCase));
                    if (index < 0) return null;
                    fallback = files;
                    count = files.Count;
                } catch (IOException) { return null; }
                  catch (UnauthorizedAccessException) { return null; }
            }
            for (int i = index+step; i >= 0 && i < count; i += step) {
                string file = At(i);
                if (file == null || !Render.Supports(file) || !File.Exists(file)) continue;
                index = i;
                Current = file;
                return file;
            }
            return null;
        }

        public void Dispose() { Release(items); items = null; }
    }

    readonly WinEvent changed;
    readonly IntPtr foreground, focus;
    readonly Action<Listing> open;
    bool registered;

    public Explorer(Action<Listing> openFile)
    {
        open = openFile;
        CreateHandle(new CreateParams { Caption = "Iksap Quick View" });
        changed = delegate { Refresh(); };
        foreground = SetWinEventHook(3, 3, IntPtr.Zero, changed, 0, 0, 0);
        focus = SetWinEventHook(0x8005, 0x8005, IntPtr.Zero, changed, 0, 0, 0);
        Refresh();
    }

    static string Class(IntPtr hwnd)
    {
        var name = new StringBuilder(128);
        GetClassName(hwnd, name, name.Capacity);
        return name.ToString();
    }

    internal static IntPtr ActiveList(out IntPtr frame)
    {
        frame = GetForegroundWindow();
        var cls = Class(frame);
        if (cls != "CabinetWClass" && cls != "ExploreWClass") return IntPtr.Zero;
        var info = new GuiInfo { size = Marshal.SizeOf(typeof(GuiInfo)) };
        if (!GetGUIThreadInfo(0, ref info) || info.active != frame || info.caret != IntPtr.Zero ||
            info.menu != IntPtr.Zero || info.focus == IntPtr.Zero) return IntPtr.Zero;
        var kind = Class(info.focus);
        if (kind != "DirectUIHWND" && kind != "SysListView32" && kind != "SHELLDLL_DefView")
            return IntPtr.Zero;
        for (var w = info.focus; w != frame && w != IntPtr.Zero; w = GetParent(w))
            if (Class(w) == "SHELLDLL_DefView") return w;
        return IntPtr.Zero;
    }

    public void Refresh()
    {
        IntPtr frame;
        bool enable = ActiveList(out frame) != IntPtr.Zero;
        if (enable == registered) return;
        if (enable) registered = RegisterHotKey(Handle, 1, 0x4000, 0x20); // MOD_NOREPEAT
        else {
            UnregisterHotKey(Handle, 1);
            registered = false;
        }
    }

    // В Windows 11 у разных вкладок один HWND. Сверяем именно активную вкладку.
    static bool MatchesTab(object window, IntPtr list, Listing selection)
    {
        var sid = new Guid("4C96BE40-915C-11CF-99D3-00AA004AE837");
        var iid = typeof(Browser).GUID;
        Browser browser;
        ((Services)window).QueryService(ref sid, ref iid, out browser);
        try {
            IntPtr hwnd;
            browser.GetWindow(out hwnd);
            if (list != hwnd && !IsChild(hwnd, list)) return false;
            if (selection == null) return true;
            object view = null;
            try {
                browser.QueryActiveShellView(out view);
                selection.Capture(view);
            } catch (COMException) { selection.Dispose(); }
              catch (InvalidCastException) { selection.Dispose(); }
            finally { Release(view); }
            return true;
        } finally { Marshal.ReleaseComObject(browser); }
    }

    static void Release(object obj)
    {
        if (obj != null && Marshal.IsComObject(obj)) Marshal.ReleaseComObject(obj);
    }

    // UI Automation возвращает видимые имена (иногда без расширений).
    // Путь берём только из выделения той же вкладки, без обхода содержимого папки.
    internal static Dictionary<string,string> SelectedPdfs(IntPtr frame, IntPtr list)
    {
        var result = new Dictionary<string,string>(StringComparer.Ordinal);
        dynamic shell = null, windows = null;
        try {
            shell = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application"));
            windows = shell.Windows();
            int count = windows.Count;
            for (int i = 0; i < count; ++i) {
                dynamic win = null, doc = null, items = null;
                try {
                    win = windows.Item(i);
                    if (win == null || (long)win.HWND != frame.ToInt64() ||
                        !MatchesTab((object)win, list, null)) continue;
                    doc = win.Document;
                    items = doc.SelectedItems();
                    int n = items.Count;
                    for (int k = 0; k < n; ++k) {
                        dynamic item = null;
                        try {
                            item = items.Item(k);
                            string name = item.Name;
                            string path = item.Path;
                            // Одинаковое отображаемое имя у двух выделенных файлов неоднозначно.
                            result[name] = !result.ContainsKey(name) && (bool)item.IsFileSystem &&
                                !(bool)item.IsFolder && Path.IsPathRooted(path) &&
                                String.Equals(Path.GetExtension(path), ".pdf", StringComparison.OrdinalIgnoreCase)
                                ? path : null;
                        } finally { Release(item); }
                    }
                    break;
                } finally { Release(items); Release(doc); Release(win); }
            }
        } finally { Release(windows); Release(shell); }
        return result;
    }

    internal static Listing Selection()
    {
        IntPtr frame;
        IntPtr list = ActiveList(out frame);
        if (list == IntPtr.Zero) return null;
        dynamic shell = null, windows = null;
        try {
            shell = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application"));
            windows = shell.Windows();
            Listing candidate = null;
            int matches = 0;
            for (int i = 0; i < windows.Count; ++i) {
                dynamic win = null, doc = null, items = null, item = null;
                try {
                    win = windows.Item(i);
                    if (win == null || (long)win.HWND != frame.ToInt64()) continue;
                    matches++;
                    doc = win.Document;
                    items = doc.SelectedItems();
                    int count = items.Count;
                    if (count > 1) {
                        if (!MatchesTab((object)win, list, null)) continue;
                        var paths = new List<string>();
                        for (int k = 0; k < count; ++k) {
                            try {
                                item = items.Item(k);
                                if (!(bool)item.IsFileSystem || (bool)item.IsFolder) continue;
                                string file = item.Path;
                                if (Path.IsPathRooted(file) && Render.Supports(file)) paths.Add(file);
                            } catch (COMException) { }
                            finally { Release(item); item = null; }
                        }
                        return paths.Count == 0 ? null : new Listing(paths);
                    }
                    if (count != 1) continue;
                    item = items.Item(0);
                    if (!(bool)item.IsFileSystem || (bool)item.IsFolder) continue;
                    string path = item.Path;
                    if (!Path.IsPathRooted(path)) continue;
                    if (!Render.Supports(path)) continue;
                    candidate = new Listing(path);
                    if (MatchesTab((object)win, list, candidate)) return candidate;
                } catch (COMException) {
                    // Закрытая вкладка или старая версия Проводника.
                } finally {
                    Release(item); Release(items); Release(doc); Release(win);
                }
            }
            return matches == 1 ? candidate : null;
        } finally { Release(windows); Release(shell); }
    }

    protected override void WndProc(ref Message m)
    {
        if (m.Msg == 0x0312 && m.WParam.ToInt32() == 1) {
            try {
                var selection = Selection();
                if (Preview.CloseActive() && (selection == null || selection.Group == null)) {
                    if (selection != null) selection.Dispose();
                    return;
                }
                if (selection != null) open(selection);
            } catch (COMException) { }
              catch (Microsoft.CSharp.RuntimeBinder.RuntimeBinderException) { }
            return;
        }
        base.WndProc(ref m);
    }

    public void Dispose()
    {
        UnhookWinEvent(foreground);
        UnhookWinEvent(focus);
        if (registered) UnregisterHotKey(Handle, 1);
        DestroyHandle();
    }
}
