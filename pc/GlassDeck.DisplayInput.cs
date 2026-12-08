// Extra Display: what the tablet does becomes mouse, touch and keyboard input
// on this PC. Compiled together with GlassDeck.Display.cs (C# 5).
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

/// Input on one monitor. Remembers what is held, so that ReleaseAll leaves
/// nothing pressed when the tablet disappears in the middle of a drag.
///
/// Windows doesn't let a normal program control windows that run as
/// administrator, so input over those does nothing.
public sealed class GlassDeckInput
{
    [StructLayout(LayoutKind.Sequential)]
    struct MOUSEINPUT { public int X, Y, Data; public uint Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)]
    struct KEYBDINPUT { public ushort Vk, Scan; public uint Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)]
    struct UNION { [FieldOffset(0)] public MOUSEINPUT Mouse; [FieldOffset(0)] public KEYBDINPUT Key; }
    [StructLayout(LayoutKind.Sequential)]
    struct INPUT { public uint Type; public UNION U; }
    [StructLayout(LayoutKind.Sequential)]
    struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct POINTER_INFO
    {
        public uint PointerType, PointerId, FrameId, PointerFlags;
        public IntPtr Device, Target;
        public POINT Pixel, Himetric, PixelRaw, HimetricRaw;
        public uint Time, HistoryCount;
        public int InputData;
        public uint KeyStates;
        public ulong PerformanceCount;
        public int ButtonChange;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct TOUCH   // POINTER_TOUCH_INFO. Info stays its own struct: Windows pads it to 96 bytes
    {
        public POINTER_INFO Info;
        public uint TouchFlags, TouchMask;
        public RECT Contact, ContactRaw;
        public uint Orientation, Pressure;
    }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, INPUT[] i, int size);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll", SetLastError = true)] static extern bool InitializeTouchInjection(uint max, uint mode);
    [DllImport("user32.dll", SetLastError = true)] static extern bool InjectTouchInput(uint n, TOUCH[] t);

    const uint Move = 0x0001, Absolute = 0x8000, VirtualDesk = 0x4000, Wheel = 0x0800, HWheel = 0x1000;
    const uint InRange = 0x2, InContact = 0x4, Cancelled = 0x8000, Down = 0x10000, Update = 0x20000, Up = 0x40000;
    const int MaxTouches = 10;

    // down flag, up flag and data for the web's button bits: left, right, middle, back, forward
    static readonly uint[,] Buttons = { { 0x2, 0x4, 0 }, { 0x8, 0x10, 0 }, { 0x20, 0x40, 0 }, { 0x80, 0x100, 1 }, { 0x80, 0x100, 2 } };

    // evdev codes above 88 → scan codes with the E0 prefix. Up to 88 they're the same number.
    static readonly Dictionary<int, ushort> Extended = new Dictionary<int, ushort> {
        { 96, 0x1C }, { 97, 0x1D }, { 98, 0x35 }, { 99, 0x37 }, { 100, 0x38 },                  // keypad Enter, right Ctrl, keypad /, Print Screen, AltGr
        { 102, 0x47 }, { 103, 0x48 }, { 104, 0x49 }, { 105, 0x4B }, { 106, 0x4D },              // Home, up, Page Up, left, right
        { 107, 0x4F }, { 108, 0x50 }, { 109, 0x51 }, { 110, 0x52 }, { 111, 0x53 },              // End, down, Page Down, Insert, Delete
        { 113, 0x20 }, { 114, 0x2E }, { 115, 0x30 }, { 163, 0x19 }, { 164, 0x22 }, { 165, 0x10 }, // mute, volume, next, play, previous
        { 125, 0x5B }, { 126, 0x5C }, { 127, 0x5D } };                                          // Windows keys, Menu

    sealed class Finger { public uint Slot; public int X, Y; }

    readonly object gate = new object();
    int left, top, width = 2, height = 2;
    bool ready;                 // no input before there is a monitor
    readonly Dictionary<int, Finger> fingers = new Dictionary<int, Finger>();
    readonly HashSet<int> keys = new HashSet<int>();
    readonly bool touch;
    int buttons;
    int? mouseFinger;           // without touch injection, the finger that is the mouse
    double restX, restY, wheelX, wheelY;

    public GlassDeckInput()
    {
        try { touch = InitializeTouchInjection(MaxTouches, 1); } catch (EntryPointNotFoundException) { }
    }

    /// Where the monitor is now.
    public void SetArea(int x, int y, int w, int h)
    {
        lock (gate) { left = x; top = y; width = w; height = h; ready = true; }
    }

    static bool Finite(double v) { return !double.IsNaN(v) && !double.IsInfinity(v); }
    static double Clamp(double v, double lo, double hi) { return !Finite(v) ? 0 : v < lo ? lo : v > hi ? hi : v; }
    int PixelX(double x) { return left + (int)Math.Round(Clamp(x, 0, 1) * (width - 1)); }
    int PixelY(double y) { return top + (int)Math.Round(Clamp(y, 0, 1) * (height - 1)); }

    static void Mouse(int x, int y, uint flags, int data)
    {
        var i = new INPUT[1];
        i[0].U.Mouse.X = x; i[0].U.Mouse.Y = y; i[0].U.Mouse.Flags = flags; i[0].U.Mouse.Data = data;
        SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
    }

    static void MouseTo(int x, int y)
    {
        // SendInput wants 0..65535 over all the monitors together
        int vx = GetSystemMetrics(76), vy = GetSystemMetrics(77), vw = GetSystemMetrics(78), vh = GetSystemMetrics(79);
        if (vw < 2 || vh < 2) return;
        Mouse((int)(((x - vx) * 65536L + 32768) / vw), (int)(((y - vy) * 65536L + 32768) / vh), Move | Absolute | VirtualDesk, 0);
    }

    void SetButtons(int now)
    {
        now &= 31;
        bool swapped = GetSystemMetrics(23) != 0;   // left-handed mouse setting
        for (int b = 0; b < 5; b++)
        {
            if (((now ^ buttons) & (1 << b)) == 0) continue;
            int k = swapped && b < 2 ? 1 - b : b;
            Mouse(0, 0, Buttons[k, (now & (1 << b)) != 0 ? 0 : 1], (int)Buttons[k, 2]);
        }
        buttons = now;
    }

    static void Key(int code, bool down)
    {
        ushort scan;
        uint flags = 8;                             // a scan code, so the PC's own keyboard layout applies
        if (code >= 1 && code <= 88) scan = (ushort)code;
        else if (Extended.TryGetValue(code, out scan)) flags |= 1;
        else return;
        if (!down) flags |= 2;
        var i = new INPUT[1];
        i[0].Type = 1;
        i[0].U.Key.Scan = scan; i[0].U.Key.Flags = flags;
        SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
    }

    // Windows wants every finger in every update; `one` is the one that changed.
    bool Inject(Finger one, uint flags)
    {
        var t = new TOUCH[fingers.Count];
        int n = 0;
        foreach (var f in fingers.Values)
        {
            t[n].Info.PointerType = 2;
            t[n].Info.PointerId = f.Slot;
            t[n].Info.PointerFlags = f == one ? flags : Update | InRange | InContact;
            t[n].Info.Pixel.X = f.X; t[n].Info.Pixel.Y = f.Y;
            t[n].TouchMask = 7;
            t[n].Contact.Left = f.X - 2; t[n].Contact.Right = f.X + 2;
            t[n].Contact.Top = f.Y - 2; t[n].Contact.Bottom = f.Y + 2;
            t[n].Orientation = 90;
            t[n].Pressure = 512;
            n++;
        }
        if (n == 0) return true;
        for (int tries = 0; tries < 3; tries++)
        {
            if (InjectTouchInput((uint)n, t)) return true;
            if (Marshal.GetLastWin32Error() != 21) break;   // ERROR_NOT_READY: too soon after the last one
            System.Threading.Thread.Sleep(1);
        }
        return false;
    }

    void Touch(int id, string phase, int x, int y)
    {
        Finger f;
        bool known = fingers.TryGetValue(id, out f);
        if (phase == "down")
        {
            if (known || mouseFinger == id) return;
            if (touch && mouseFinger == null && fingers.Count < MaxTouches)
            {
                uint slot = 0;
                while (SlotTaken(slot)) slot++;
                f = new Finger { Slot = slot, X = x, Y = y };
                fingers[id] = f;
                if (Inject(f, Down | InRange | InContact)) return;
                fingers.Remove(id);
            }
            // Windows refused: the first finger is the mouse
            if (fingers.Count == 0 && mouseFinger == null) { mouseFinger = id; MouseTo(x, y); SetButtons(1); }
        }
        else if (phase == "move")
        {
            if (known) { f.X = x; f.Y = y; Inject(f, Update | InRange | InContact); }
            else if (mouseFinger == id) MouseTo(x, y);
        }
        else if (phase == "up" || phase == "cancel")
        {
            if (known)
            {
                // a finger has to leave from where it was last seen
                Inject(f, phase == "up" ? Up : Up | Cancelled);
                fingers.Remove(id);
            }
            else if (mouseFinger == id) { mouseFinger = null; SetButtons(0); }
        }
    }

    bool SlotTaken(uint s)
    {
        foreach (var f in fingers.Values) if (f.Slot == s) return true;
        return false;
    }

    /// One message from the tablet.
    public void Handle(GlassDeckDisplayMessage m)
    {
        lock (gate)
        {
            if (!ready) return;
            switch (m.T)
            {
                case "pointer":
                    MouseTo(PixelX(m.X), PixelY(m.Y));
                    SetButtons(Int(m.Buttons));
                    break;
                case "move":
                    // from where the pointer is, so it runs on onto the other monitors
                    restX += Clamp(m.DX, -1, 1) * width;
                    restY += Clamp(m.DY, -1, 1) * height;
                    int dx = (int)restX, dy = (int)restY;
                    restX -= dx; restY -= dy;
                    POINT p;
                    if ((dx != 0 || dy != 0) && GetCursorPos(out p)) MouseTo(p.X + dx, p.Y + dy);
                    SetButtons(Int(m.Buttons));
                    break;
                case "wheel":
                    // 100 pixels are one notch (120); down is negative on Windows
                    wheelX += Clamp(m.DX, -2000, 2000) * 1.2;
                    wheelY -= Clamp(m.DY, -2000, 2000) * 1.2;
                    int wx = (int)wheelX, wy = (int)wheelY;
                    wheelX -= wx; wheelY -= wy;
                    if (wy != 0) Mouse(0, 0, Wheel, wy);
                    if (wx != 0) Mouse(0, 0, HWheel, wx);
                    break;
                case "touch":
                    Touch(Int(m.Id), m.Phase, PixelX(m.X), PixelY(m.Y));
                    break;
                case "key":
                    int code = Int(m.Code);
                    if (m.Down) keys.Add(code); else keys.Remove(code);
                    Key(code, m.Down);
                    break;
            }
        }
    }

    static int Int(double v) { return (int)Clamp(v, -1, 1000000); }

    /// Windows drops a finger that isn't reported for a while, also one that
    /// just rests on the screen. Called several times a second.
    public void KeepTouches()
    {
        lock (gate) if (fingers.Count > 0) Inject(null, 0);
    }

    /// Lets go of every button, finger and key.
    public void ReleaseAll()
    {
        lock (gate)
        {
            foreach (int id in new List<int>(fingers.Keys)) Touch(id, "cancel", 0, 0);
            mouseFinger = null;
            SetButtons(0);
            foreach (int k in keys) Key(k, false);
            keys.Clear();
        }
    }
}
