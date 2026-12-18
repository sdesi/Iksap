using Microsoft.Win32;
using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

// Shared brushes update the current page and all existing controls in place.
static class WindowColors
{
    [DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd,int attribute,ref int value,int size);

    public static readonly SolidColorBrush Background = new SolidColorBrush();
    public static readonly SolidColorBrush Text = new SolidColorBrush();
    public static readonly SolidColorBrush Secondary = new SolidColorBrush();
    public static readonly SolidColorBrush Rule = new SolidColorBrush();
    public static readonly SolidColorBrush Accent = new SolidColorBrush();
    public static readonly SolidColorBrush Success = new SolidColorBrush();
    public static readonly SolidColorBrush Warning = new SolidColorBrush();
    public static readonly SolidColorBrush Error = new SolidColorBrush();
    public static readonly SolidColorBrush Notice = new SolidColorBrush();
    public static readonly SolidColorBrush Blue = new SolidColorBrush();

    public static void Attach(Window window)
    {
        window.Background = Background;
        window.Foreground = Text;
        window.SourceInitialized += delegate {
            var handle = new WindowInteropHelper(window).Handle;
            Apply(handle);
            HwndSource.FromHwnd(handle).AddHook(OnMessage);
        };
    }

    static IntPtr OnMessage(IntPtr hwnd,int msg,IntPtr w,IntPtr l,ref bool handled)
    {
        if (msg == 0x1A) Apply(hwnd); // WM_SETTINGCHANGE
        return IntPtr.Zero;
    }

    static void Apply(IntPtr hwnd)
    {
        bool dark = false;
        try {
            var value = Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme",1);
            dark = value is int && (int)value == 0;
        } catch (System.Security.SecurityException) {}
          catch (System.IO.IOException) {}
          catch (UnauthorizedAccessException) {}
        int flag = dark ? 1 : 0;
        bool immersive = DwmSetWindowAttribute(hwnd,20,ref flag,4) == 0 ||
            DwmSetWindowAttribute(hwnd,19,ref flag,4) == 0;
        byte gray = (byte)(dark ? 32 : 243);
        int color = gray * 0x010101;
        if (DwmSetWindowAttribute(hwnd,35,ref color,4) != 0)
            gray = (byte)(dark ? (immersive ? 0 : 32) : 255);
        Background.Color = Color.FromRgb(gray,gray,gray);
        Text.Color = dark ? Color.FromRgb(242,242,244) : Color.FromRgb(28,29,31);
        Secondary.Color = dark ? Color.FromRgb(183,186,194) : Color.FromRgb(103,108,119);
        Rule.Color = dark ? Color.FromRgb(68,70,75) : Color.FromRgb(218,220,224);
        Accent.Color = dark ? Color.FromRgb(255,154,94) : Color.FromRgb(232,85,11);
        Success.Color = dark ? Color.FromRgb(89,211,167) : Color.FromRgb(0,130,92);
        Warning.Color = dark ? Accent.Color : Color.FromRgb(185,70,6);
        Error.Color = dark ? Color.FromRgb(255,118,144) : Color.FromRgb(196,40,69);
        Notice.Color = dark ? Color.FromRgb(78,49,35) : Color.FromRgb(255,239,227);
        Blue.Color = dark ? Color.FromRgb(129,185,255) : Colors.RoyalBlue;
    }
}
