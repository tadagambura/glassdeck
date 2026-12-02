// Win32 helpers for the GlassDeck server. Compiled at start-up by Add-Type,
// so nothing has to be installed on the PC.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

public static class GlassDeckNative
{
    // ---------------------------------------------------------------- keys
    [DllImport("user32.dll")]
    static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);

    public static void Key(byte vk)
    {
        keybd_event(vk, 0, 0, UIntPtr.Zero);
        keybd_event(vk, 0, 2, UIntPtr.Zero);
    }

    // ------------------------------------------------------------- windows
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct POINT { public int X, Y; }

    [StructLayout(LayoutKind.Sequential)]
    struct WINDOWPLACEMENT
    {
        public int length, flags, showCmd;
        public POINT ptMinPosition, ptMaxPosition;
        public RECT rcNormalPosition;
    }

    delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hWnd, uint cmd);
    [DllImport("user32.dll")] static extern int GetWindowTextLength(IntPtr hWnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] static extern bool GetWindowPlacement(IntPtr hWnd, ref WINDOWPLACEMENT p);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hWnd, int attr, out int value, int size);

    const int SW_RESTORE = 9, SW_MAXIMIZE = 3, SW_SHOWMAXIMIZED = 3;
    const uint SWP_NOZORDER = 0x0004, SWP_NOACTIVATE = 0x0010;

    static bool IsCloaked(IntPtr h)
    {
        int cloaked;
        return DwmGetWindowAttribute(h, 14 /*DWMWA_CLOAKED*/, out cloaked, 4) == 0 && cloaked != 0;
    }

    /// Visible, titled, top-level, un-owned windows of the given process ids.
    public static IntPtr[] WindowsOf(int[] pids)
    {
        var want = new HashSet<uint>();
        foreach (var p in pids) want.Add((uint)p);
        var found = new List<IntPtr>();
        EnumWindows(delegate (IntPtr h, IntPtr l)
        {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (want.Contains(pid) && IsWindowVisible(h) && GetWindow(h, 4 /*GW_OWNER*/) == IntPtr.Zero
                && GetWindowTextLength(h) > 0 && !IsCloaked(h))
                found.Add(h);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    public static int ProcessIdOf(IntPtr h)
    {
        uint pid;
        GetWindowThreadProcessId(h, out pid);
        return (int)pid;
    }

    /// Moves a window onto the monitor whose work area is given, keeping it
    /// maximised if it was, otherwise centring it at its current size.
    public static bool MoveToArea(IntPtr h, int x, int y, int w, int hgt)
    {
        if (h == IntPtr.Zero) return false;
        var wp = new WINDOWPLACEMENT();
        wp.length = Marshal.SizeOf(typeof(WINDOWPLACEMENT));
        GetWindowPlacement(h, ref wp);
        bool wasMax = wp.showCmd == SW_SHOWMAXIMIZED;
        if (wasMax || wp.showCmd == 2 /*minimised*/) ShowWindow(h, SW_RESTORE);

        RECT r;
        GetWindowRect(h, out r);
        int cw = Math.Min(r.Right - r.Left, w), ch = Math.Min(r.Bottom - r.Top, hgt);
        int nx = x + (w - cw) / 2, ny = y + (hgt - ch) / 2;
        SetWindowPos(h, IntPtr.Zero, nx, ny, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
        if (wasMax) ShowWindow(h, SW_MAXIMIZE);
        SetForegroundWindow(h);
        return true;
    }

    public static void Focus(IntPtr h)
    {
        var wp = new WINDOWPLACEMENT();
        wp.length = Marshal.SizeOf(typeof(WINDOWPLACEMENT));
        GetWindowPlacement(h, ref wp);
        if (wp.showCmd == 2) ShowWindow(h, SW_RESTORE);
        SetForegroundWindow(h);
    }

    // --------------------------------------------------------------- icons
    [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellItemImageFactory
    {
        [PreserveSig] int GetImage(SIZE size, int flags, out IntPtr phbm);
    }

    [StructLayout(LayoutKind.Sequential)]
    struct SIZE { public int cx, cy; }

    [StructLayout(LayoutKind.Sequential)]
    struct BITMAP
    {
        public int bmType, bmWidth, bmHeight, bmWidthBytes;
        public ushort bmPlanes, bmBitsPixel;
        public IntPtr bmBits;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct BITMAPINFOHEADER
    {
        public uint biSize; public int biWidth, biHeight; public ushort biPlanes, biBitCount;
        public uint biCompression, biSizeImage; public int biXPelsPerMeter, biYPelsPerMeter;
        public uint biClrUsed, biClrImportant;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct DIBSECTION
    {
        public BITMAP dsBm; public BITMAPINFOHEADER dsBmih;
        public uint dsBitfields0, dsBitfields1, dsBitfields2;
        public IntPtr dshSection; public uint dsOffset;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr pbc,
        [MarshalAs(UnmanagedType.LPStruct)] Guid riid,
        [MarshalAs(UnmanagedType.Interface)] out IShellItemImageFactory ppv);

    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr h);
    [DllImport("gdi32.dll")] static extern int GetObject(IntPtr h, int size, ref DIBSECTION ds);

    /// A large icon (PNG) for anything the shell can name: an exe, a .lnk,
    /// or "shell:AppsFolder\<AppID>" for Start-menu and Store apps.
    public static byte[] ShellIconPng(string parsingName, int size)
    {
        IShellItemImageFactory f;
        SHCreateItemFromParsingName(parsingName, IntPtr.Zero, typeof(IShellItemImageFactory).GUID, out f);
        IntPtr hbm;
        var sz = new SIZE(); sz.cx = size; sz.cy = size;
        int hr = f.GetImage(sz, 0x1 | 0x4 /*BIGGERSIZEOK | ICONONLY*/, out hbm);
        Marshal.ReleaseComObject(f);
        if (hr != 0) throw new COMException("GetImage failed", hr);
        try
        {
            var ds = new DIBSECTION();
            int got = GetObject(hbm, Marshal.SizeOf(typeof(DIBSECTION)), ref ds);
            int w = ds.dsBm.bmWidth, h = ds.dsBm.bmHeight;
            if (got == 0 || ds.dsBm.bmBits == IntPtr.Zero || ds.dsBm.bmBitsPixel != 32)
            {
                using (var plain = Image.FromHbitmap(hbm)) return ToPng(plain);
            }
            bool bottomUp = ds.dsBmih.biHeight > 0;
            int stride = ds.dsBm.bmWidthBytes;
            var px = new byte[stride * h];
            Marshal.Copy(ds.dsBm.bmBits, px, 0, px.Length);
            using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppPArgb))
            {
                var data = bmp.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppPArgb);
                for (int y = 0; y < h; y++)
                {
                    int src = (bottomUp ? h - 1 - y : y) * stride;
                    Marshal.Copy(px, src, IntPtr.Add(data.Scan0, y * data.Stride), w * 4);
                }
                bmp.UnlockBits(data);
                return ToPng(bmp);
            }
        }
        finally { DeleteObject(hbm); }
    }

    public static byte[] ExeIconPng(string path)
    {
        using (var ico = Icon.ExtractAssociatedIcon(path))
        using (var bmp = ico.ToBitmap()) return ToPng(bmp);
    }

    static byte[] ToPng(Image img)
    {
        using (var ms = new MemoryStream()) { img.Save(ms, ImageFormat.Png); return ms.ToArray(); }
    }
}
