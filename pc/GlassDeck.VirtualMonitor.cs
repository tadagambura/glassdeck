// Extra Display: brings the virtual monitor up through the helper, sets its
// size, and checks that the real monitors are as they were. Compiled together
// with GlassDeck.Display.cs (C# 5).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading;

/// The monitors on the desktop, as Windows' display settings have them.
public static class GlassDeckScreens
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    internal struct DEVMODE
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        public short SpecVersion, DriverVersion, Size, DriverExtra;
        public int Fields, X, Y, Orientation, FixedOutput;
        public short Color, Duplex, YResolution, TTOption, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
        public short LogPixels;
        public int BitsPerPel, Width, Height, Flags, Frequency;
        public int IcmMethod, IcmIntent, MediaType, DitherType, Reserved1, Reserved2, PanningWidth, PanningHeight;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct DISPLAY_DEVICE
    {
        public int Size;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Description;
        public int State;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Id;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Key;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string device, uint i, ref DISPLAY_DEVICE d, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsEx(string device, int mode, ref DEVMODE m, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsEx(string device, ref DEVMODE m, IntPtr hwnd, uint flags, IntPtr p);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "ChangeDisplaySettingsEx")] static extern int ApplyDisplaySettings(string device, IntPtr m, IntPtr hwnd, uint flags, IntPtr p);

    const int Position = 0x20, Size = 0x80000 | 0x100000, Frequency = 0x400000;
    const uint Save = 1, SetPrimary = 0x10, Later = 0x10000000;

    internal sealed class Screen
    {
        public string Device, Description, Id;
        public bool Attached;
        public DEVMODE Mode;
        public bool Ours { get { return Id.IndexOf("MttVDD", StringComparison.OrdinalIgnoreCase) >= 0; } }
        public bool SameAs(Screen o)
        {
            return Mode.X == o.Mode.X && Mode.Y == o.Mode.Y && Mode.Width == o.Mode.Width && Mode.Height == o.Mode.Height
                && Mode.Orientation == o.Mode.Orientation && Mode.Frequency == o.Mode.Frequency;
        }
    }

    static DEVMODE NewMode()
    {
        var m = new DEVMODE();
        m.Size = (short)Marshal.SizeOf(typeof(DEVMODE));
        return m;
    }

    internal static bool Current(string device, out DEVMODE m)
    {
        m = NewMode();
        return EnumDisplaySettingsEx(device, -1, ref m, 0) && m.Width > 0;
    }

    internal static List<Screen> All()
    {
        var list = new List<Screen>();
        for (uint i = 0; i < 64; i++)
        {
            var d = new DISPLAY_DEVICE();
            d.Size = Marshal.SizeOf(typeof(DISPLAY_DEVICE));
            if (!EnumDisplayDevices(null, i, ref d, 0)) break;
            if ((d.State & 8) != 0) continue;          // mirroring driver
            var s = new Screen { Device = d.Name, Description = d.Description, Id = d.Id ?? "" };
            DEVMODE m;
            s.Attached = (d.State & 1) != 0 && Current(d.Name, out m);
            if (s.Attached) { Current(d.Name, out m); s.Mode = m; }
            list.Add(s);
        }
        return list;
    }

    internal static List<Screen> Real()
    {
        return All().FindAll(delegate (Screen s) { return s.Attached && !s.Ours; });
    }

    internal static Screen Ours(bool attachedOnly)
    {
        return All().Find(delegate (Screen s) { return s.Ours && (s.Attached || !attachedOnly); });
    }

    /// One line per monitor, for logs and tests.
    public static string[] Describe()
    {
        var list = new List<string>();
        foreach (var s in All())
            if (s.Attached) list.Add(string.Format("{0} {1}x{2}@{3} at {4},{5} turned {6} [{7}]{8}", s.Device, s.Mode.Width, s.Mode.Height, s.Mode.Frequency, s.Mode.X, s.Mode.Y, s.Mode.Orientation, s.Description, s.Ours ? " virtual" : ""));
        return list.ToArray();
    }

    /// Gives our monitor its size. Its place stays where Windows put it (it
    /// remembers the last one), or is right of the others if it has none.
    internal static bool SetOurs(Screen s, int w, int h, int rate, bool place)
    {
        var m = NewMode();
        int best = -1;
        DEVMODE pick = m;
        for (int i = 0; EnumDisplaySettingsEx(s.Device, i, ref m, 0); i++)
        {
            if (m.Width != w || m.Height != h || m.BitsPerPel != 32) continue;
            int off = Math.Abs(m.Frequency - rate);
            if (best < 0 || off < best) { best = off; pick = m; }
        }
        if (best < 0) return false;
        pick.Fields = Size | Frequency;
        if (place || !s.Attached)
        {
            int right = 0;
            foreach (var r in Real()) right = Math.Max(right, r.Mode.X + r.Mode.Width);
            pick.X = right; pick.Y = 0;
            pick.Fields |= Position;
        }
        return ChangeDisplaySettingsEx(s.Device, ref pick, IntPtr.Zero, Save | Later, IntPtr.Zero) == 0
            && ApplyDisplaySettings(null, IntPtr.Zero, IntPtr.Zero, 0, IntPtr.Zero) == 0;
    }

    internal static bool Same(List<Screen> before)
    {
        var now = Real();
        foreach (var b in before)
        {
            var n = now.Find(delegate (Screen s) { return s.Device == b.Device; });
            if (n == null || !n.SameAs(b)) return false;
        }
        return true;
    }

    /// Puts real monitors that Windows moved or switched off back as they were.
    /// Does nothing when they are unchanged.
    internal static bool Restore(List<Screen> before)
    {
        if (before.Count == 0 || Same(before)) return true;
        var there = All();
        foreach (var b in before)
        {
            // one that was unplugged meanwhile isn't ours to put back
            if (!there.Exists(delegate (Screen s) { return s.Device == b.Device; })) continue;
            var m = b.Mode;
            m.Fields = Position | Size | Frequency | 0x80;       // and the rotation
            ChangeDisplaySettingsEx(b.Device, ref m, IntPtr.Zero, Save | Later | (m.X == 0 && m.Y == 0 ? SetPrimary : 0), IntPtr.Zero);
        }
        ApplyDisplaySettings(null, IntPtr.Zero, IntPtr.Zero, 0, IntPtr.Zero);
        return Same(before);
    }
}

/// The virtual monitor while it exists. Start blocks for a few seconds, so the
/// stream calls it on its own thread.
public sealed class GlassDeckVirtualMonitor
{
    public const string Task = "GlassDeck Display";
    static readonly Semaphore One = new Semaphore(1, 1);   // the next one waits until the last is gone

    readonly object gate = new object();
    NamedPipeServerStream pipe;
    volatile bool stopping;
    bool owner;

    /// Called once if the monitor disappears by itself.
    internal Action Lost;

    void Check() { if (stopping) throw new OperationCanceledException("The display was closed."); }

    /// Adds the monitor and returns where it is. Throws a text for the tablet.
    internal GlassDeckMonitor Start(int w, int h, int rate)
    {
        lock (gate)
        {
            Check();
            if (!One.WaitOne(20000)) throw new InvalidOperationException("The last extra display is still closing.");
            owner = true;
            if (GlassDeckScreens.Ours(true) != null) throw new InvalidOperationException("Another program is already using a virtual display.");
            var before = GlassDeckScreens.Real();

            // only this user can open the pipe
            var acl = new PipeSecurity();
            acl.AddAccessRule(new PipeAccessRule(WindowsIdentity.GetCurrent().User, PipeAccessRights.FullControl, AccessControlType.Allow));
            pipe = new NamedPipeServerStream("GlassDeck.Display", PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 256, 256, acl);
            var connected = pipe.BeginWaitForConnection(null, null);
            RunTask();
            Wait(connected, 15000, "The display helper didn't start. Run install.cmd on the PC again.");
            pipe.EndWaitForConnection(connected);
            var line = Encoding.ASCII.GetBytes(w + " " + h + " " + rate + "\n");
            pipe.Write(line, 0, line.Length);
            string answer = ReadLine(35000);
            if (answer != "ok") throw new InvalidOperationException(answer.Length > 0 ? answer : "The display helper stopped.");
            WatchPipe();

            // the monitor shows up a moment after the device
            var waited = Stopwatch.StartNew();
            bool set = false;
            GlassDeckScreens.Screen s = null;
            while (!set)
            {
                Check();
                if (waited.ElapsedMilliseconds > 15000) throw new InvalidOperationException("Windows didn't turn the extra display on.");
                s = GlassDeckScreens.Ours(false);
                if (s != null) set = GlassDeckScreens.SetOurs(s, w, h, rate, false) && (s = GlassDeckScreens.Ours(true)) != null && s.Mode.Width == w && s.Mode.Height == h;
                if (!set) Thread.Sleep(250);
            }
            Settle(before, s, w, h, rate);
            s = GlassDeckScreens.Ours(true);
            if (s == null) throw new InvalidOperationException("Windows turned the extra display off again.");
            return GlassDeckMonitor.At(s.Device);
        }
    }

    // Windows may rearrange everything when a monitor comes. Real monitors go
    // back to exactly how they were, and ours goes to the right of them.
    static void Settle(List<GlassDeckScreens.Screen> before, GlassDeckScreens.Screen ours, int w, int h, int rate)
    {
        for (int i = 0; i < 4; i++)
        {
            Thread.Sleep(400);
            if (GlassDeckScreens.Same(before)) continue;
            GlassDeckScreens.SetOurs(ours, w, h, rate, true);
            GlassDeckScreens.Restore(before);
        }
    }

    static void RunTask()
    {
        var i = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "schtasks.exe"), "/run /tn \"" + Task + "\"");
        i.UseShellExecute = false;
        i.CreateNoWindow = true;
        using (var p = Process.Start(i))
        {
            if (!p.WaitForExit(10000) || p.ExitCode != 0)
                throw new InvalidOperationException("The display helper couldn't be started. Run install.cmd on the PC again.");
        }
    }

    void Wait(IAsyncResult r, int ms, string error)
    {
        for (int t = 0; !r.AsyncWaitHandle.WaitOne(100); t += 100)
        {
            Check();
            if (t >= ms) throw new InvalidOperationException(error);
        }
    }

    string ReadLine(int ms)
    {
        var s = new MemoryStream();
        var b = new byte[1];
        while (s.Length < 200)
        {
            var r = pipe.BeginRead(b, 0, 1, null, null);
            Wait(r, ms, "The display helper didn't answer.");
            if (pipe.EndRead(r) != 1 || b[0] == '\n') break;
            s.WriteByte(b[0]);
        }
        return Encoding.UTF8.GetString(s.ToArray());
    }

    // the helper never writes again, so a finished read means it's gone
    void WatchPipe()
    {
        var p = pipe;
        GlassDeckStream.Spawn(delegate ()
        {
            try { p.Read(new byte[1], 0, 1); } catch (Exception) { }
            var lost = Lost;
            if (!stopping && lost != null) lost();
        }, "GlassDeck display helper");
    }

    /// Removes the monitor, waits until it's gone and checks the others.
    internal void Stop()
    {
        stopping = true;          // ends a Start that is still waiting
        lock (gate)
        {
            if (!owner) return;
            owner = false;
            try
            {
                var before = GlassDeckScreens.Real();
                if (pipe != null) pipe.Dispose();
                for (int i = 0; i < 40 && GlassDeckScreens.Ours(true) != null; i++) Thread.Sleep(250);
                for (int i = 0; i < 4; i++) { Thread.Sleep(400); GlassDeckScreens.Restore(before); }
            }
            finally { One.Release(); }
        }
    }
}
