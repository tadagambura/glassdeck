// Lighting: a client for OpenRGB's SDK server (127.0.0.1:6742).
// Protocol: OpenRGB's Documentation/OpenRGBSDK.md, checked against the source of
// release 1.1, which speaks version 6. Older servers are read at their own version.
// Compiled by Windows PowerShell 5.1's Add-Type, so this stays C# 5.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

public sealed class RgbMode
{
    public string Name;
    public int Value;               // only sent below protocol 6
    public uint Flags;
    public uint SpeedMin, SpeedMax, Speed;
    public uint BrightnessMin, BrightnessMax, Brightness;
    public uint ColorsMin, ColorsMax;
    public uint Direction, ColorMode;
    public uint[] Colors;           // 0x00BBGGRR

    public const uint HasSpeed = 1u << 0, HasBrightness = 1u << 4, HasLedColors = 1u << 5, HasOwnColors = 1u << 6,
        HasRandom = 1u << 7, SavesItself = 1u << 9, WholeDevice = 1u << 10;
    public bool Has(uint flag) { return (Flags & flag) != 0; }
    public RgbMode Copy() { RgbMode m = (RgbMode)MemberwiseClone(); m.Colors = (uint[])Colors.Clone(); return m; }
}

public sealed class RgbZone
{
    public int Index;
    public string Name;             // the header's own name, e.g. D_LED1
    public string DisplayName;      // a name given by the user, or ""
    public int Type;
    public int LedsMin, LedsMax, Leds;
    public uint Flags;
    public bool Resizable;
    public int[] Columns;           // per LED, its column in the keyboard's grid; null if it has none
    public int Width;
    public int ActiveMode = -1;     // -1: follows the device's mode
    public List<RgbMode> Modes = new List<RgbMode>();
}

public sealed class RgbDevice
{
    public uint Id;                 // what requests about this device carry
    public int Type;
    public string Name, DisplayName = "", Vendor = "", Description, Version;
    public int ActiveMode;
    public int Leds;
    public uint[] Colors = new uint[0];     // what OpenRGB last put on each LED; built-in effects don't show here
    public uint Flags;
    public List<RgbMode> Modes = new List<RgbMode>();
    public List<RgbZone> Zones = new List<RgbZone>();

    static readonly string[] Types = {
        "motherboard", "ram", "gpu", "cooler", "ledstrip", "keyboard", "mouse", "mousemat", "headset",
        "headsetstand", "gamepad", "light", "speaker", "virtual", "storage", "case", "microphone",
        "accessory", "keypad", "laptop", "monitor" };
    public string TypeName { get { return Type >= 0 && Type < Types.Length ? Types[Type] : "other"; } }
}

// A USB chip as OpenRGB's own device search sees it.
public sealed class RgbChip
{
    public int VendorId, ProductId, UsagePage, Usage;
    public string Product;
}

public enum RgbFault { None, Refused, NotOpenRgb, Timeout, Dropped, Other }

public sealed class RgbException : Exception
{
    public readonly RgbFault Fault;
    public RgbException(RgbFault fault, string message) : base(message) { Fault = fault; }
}

public sealed class OpenRgbClient : IDisposable
{
    public const int MaxProtocol = 6;
    const int MaxPacket = 8 * 1024 * 1024;

    const uint ReqCount = 0, ReqData = 1, Ack = 10, ReqProtocol = 40;
    const uint SetClientName = 50, SetServerName = 51, SetClientFlags = 52, SetServerFlags = 53;
    const uint RgbResizeZone = 1000, RgbUpdateLeds = 1050, RgbUpdateZoneLeds = 1051, RgbSetCustomMode = 1100, RgbUpdateMode = 1101, RgbUpdateZoneMode = 1103;
    const uint NoReply = 0xFFFFFFFF;
    const uint DeviceListUpdated = 100, DetectionStarted = 101, DetectionProgress = 102, DetectionComplete = 103, GetHidInfo = 121;

    const uint ClientRgb = 1u << 0, ClientRequestLocal = 1u << 16;
    const uint ServerLocalClient = 1u << 16;

    sealed class Packet { public uint Device, Id; public byte[] Data; }

    Socket sock;
    uint status;                    // of the last acknowledged request; 0 is fine
    public int Protocol { get; private set; }
    public string ServerName { get; private set; }
    public bool Detecting { get; private set; }
    public bool LocalClient { get; private set; }
    // Set when OpenRGB found or lost a device. Whoever acts on it clears it.
    public bool ListChanged;
    // How long one request may take before it is sent again, and then given up.
    public int ReplyTimeoutMs = 2000;

    public OpenRgbClient() { ServerName = ""; }

    public void Connect(int port, int timeoutMs)
    {
        sock = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp);
        sock.NoDelay = true;
        sock.SendTimeout = timeoutMs;
        IAsyncResult ar = sock.BeginConnect(new IPEndPoint(IPAddress.Loopback, port), null, null);
        if (!ar.AsyncWaitHandle.WaitOne(timeoutMs)) throw new RgbException(RgbFault.Refused, "Nothing answered on port " + port + ".");
        try { sock.EndConnect(ar); }
        catch (SocketException) { throw new RgbException(RgbFault.Refused, "Nothing is listening on port " + port + "."); }

        // Not Ask(): whether acknowledgements follow depends on the answer to this.
        Send(0, ReqProtocol, BitConverter.GetBytes((uint)MaxProtocol));
        int until = Deadline(ReplyTimeoutMs);
        while (true)
        {
            Packet p = Read(until);
            if (p == null) throw new RgbException(RgbFault.Timeout, "Port " + port + " is open, but OpenRGB didn't answer there.");
            if (p.Id != ReqProtocol) continue;
            uint server = new Reader(p.Data).U32();
            Protocol = (int)Math.Min(server, (uint)MaxProtocol);
            break;
        }
        Send(0, SetClientName, Encoding.ASCII.GetBytes("GlassDeck\0"));
        if (Protocol >= 6)
        {
            byte[] flags = Ask(0, SetClientFlags, SetServerFlags, BitConverter.GetBytes(ClientRgb | ClientRequestLocal));
            LocalClient = flags != null && (new Reader(flags).U32() & ServerLocalClient) != 0;
        }
    }

    public List<RgbDevice> GetDevices()
    {
        byte[] data = Ask(0, ReqCount, ReqCount, new byte[0]);
        if (data == null) throw new RgbException(RgbFault.Other, "OpenRGB didn't say which devices it has.");
        Reader r = new Reader(data);
        uint count = r.U32();
        if (count > 1024) throw new RgbException(RgbFault.Other, "OpenRGB reported " + count + " devices.");
        List<uint> ids = new List<uint>();
        // from version 6 devices have lasting ids; before that, their position
        for (uint i = 0; i < count; i++) ids.Add(Protocol >= 6 ? r.U32() : i);

        List<RgbDevice> list = new List<RgbDevice>();
        foreach (uint id in ids)
        {
            byte[] d = Ask(id, ReqData, ReqData, Protocol >= 6 ? new byte[0] : BitConverter.GetBytes((uint)Protocol));
            if (d != null) list.Add(ParseDevice(id, d, Protocol));   // null: unplugged since the count
        }
        return list;
    }

    // null when this server can't or won't say (before 1.0, or not a local client)
    public List<RgbChip> GetChips()
    {
        if (Protocol < 6 || !LocalClient) return null;
        byte[] data = Ask(0, GetHidInfo, GetHidInfo, new byte[0]);
        if (data == null) return null;
        Reader r = new Reader(data);
        r.U32();
        int n = r.U16();
        List<RgbChip> list = new List<RgbChip>();
        for (int i = 0; i < n; i++)
        {
            RgbChip c = new RgbChip();
            c.VendorId = r.U16(); c.ProductId = r.U16(); r.U16();
            c.UsagePage = r.U16(); c.Usage = r.U16(); r.U32();
            r.Str(); r.Str();       // serial number and maker: not needed, not kept
            c.Product = r.Str();
            r.Str();
            list.Add(c);
        }
        return list;
    }

    // ------------------------------------------------------------- changing
    // OpenRGB 1.1 saves the new size before it acknowledges this, and loads it
    // again at its next start.
    public void ResizeZone(RgbDevice d, int zone, int leds) { Do(d.Id, RgbResizeZone, Join(Int(zone), Int(leds))); }

    public void UpdateMode(RgbDevice d, int mode) { Do(d.Id, RgbUpdateMode, Sized(Int(mode), ModeBytes(d.Modes[mode], Protocol))); }

    // mode -1: the zone follows the device's mode again. Protocol 6 and up.
    public void UpdateZoneMode(RgbDevice d, RgbZone z, int mode)
    {
        Do(d.Id, RgbUpdateZoneMode, Sized(Int(z.Index), Int(mode), mode >= 0 ? ModeBytes(z.Modes[mode], Protocol) : new byte[0]));
    }

    public void SetCustomMode(RgbDevice d) { Do(d.Id, RgbSetCustomMode, new byte[0]); }

    // colours are 0x00BBGGRR, at most as many as the zone has LEDs
    public void UpdateZoneLeds(RgbDevice d, int zone, uint[] colors) { Do(d.Id, RgbUpdateZoneLeds, Sized(Int(zone), ColorBytes(colors))); }

    // every LED of the device, zone after zone
    public void UpdateLeds(RgbDevice d, uint[] colors) { Do(d.Id, RgbUpdateLeds, Sized(ColorBytes(colors))); }

    // One picture of a moving effect; zone -1 is the whole device. Waits only
    // briefly and never sends it twice: the next one is already due. False if
    // OpenRGB didn't confirm it in time.
    public bool Frame(RgbDevice d, int zone, uint[] colors)
    {
        uint id = zone < 0 ? RgbUpdateLeds : RgbUpdateZoneLeds;
        Send(d.Id, id, zone < 0 ? Sized(ColorBytes(colors)) : Sized(Int(zone), ColorBytes(colors)));
        if (Protocol < 6) { Pump(); return true; }
        int until = Deadline(150);
        while (true)
        {
            Packet p = Read(until);
            if (p == null) return false;
            if (p.Id == Ack && p.Device == d.Id && new Reader(p.Data).U32() == id) return true;
        }
    }

    // Takes in what OpenRGB sent by itself. Throws if the connection is gone.
    public void Pump()
    {
        try { while (sock.Poll(0, SelectMode.SelectRead)) Read(Deadline(ReplyTimeoutMs)); }
        catch (SocketException) { throw new RgbException(RgbFault.Dropped, "OpenRGB closed the connection."); }
    }

    static byte[] ColorBytes(uint[] colors)
    {
        byte[] c = new byte[2 + colors.Length * 4];
        BitConverter.GetBytes((ushort)colors.Length).CopyTo(c, 0);
        for (int i = 0; i < colors.Length; i++) BitConverter.GetBytes(colors[i]).CopyTo(c, 2 + i * 4);
        return c;
    }

    void Do(uint device, uint id, byte[] data)
    {
        if (Protocol < 6) { Send(device, id, data); return; }   // never acknowledged
        Ask(device, id, NoReply, data);
        if (status != 0) throw new RgbException(RgbFault.Other, "OpenRGB refused a change (request " + id + ", status " + status + ").");
    }

    static byte[] Int(int n) { return BitConverter.GetBytes(n); }
    static byte[] Join(params byte[][] parts)
    {
        MemoryStream m = new MemoryStream();
        foreach (byte[] p in parts) m.Write(p, 0, p.Length);
        return m.ToArray();
    }
    // most changes start with their own length, itself included
    static byte[] Sized(params byte[][] parts) { byte[] b = Join(parts); return Join(Int(b.Length + 4), b); }

    static byte[] ModeBytes(RgbMode m, int v)
    {
        MemoryStream s = new MemoryStream();
        BinaryWriter w = new BinaryWriter(s);
        byte[] name = Encoding.UTF8.GetBytes(m.Name + "\0");
        w.Write((ushort)name.Length); w.Write(name);
        if (v < 6) w.Write(m.Value);
        w.Write(m.Flags); w.Write(m.SpeedMin); w.Write(m.SpeedMax);
        if (v >= 3) { w.Write(m.BrightnessMin); w.Write(m.BrightnessMax); }
        w.Write(m.ColorsMin); w.Write(m.ColorsMax); w.Write(m.Speed);
        if (v >= 3) w.Write(m.Brightness);
        w.Write(m.Direction); w.Write(m.ColorMode);
        w.Write((ushort)m.Colors.Length);
        foreach (uint c in m.Colors) w.Write(c);
        return s.ToArray();
    }

    // ------------------------------------------------------------- parsing
    public static RgbDevice ParseDevice(uint id, byte[] data, int v)
    {
        Reader r = new Reader(data);
        r.U32();                    // size of the whole block
        RgbDevice d = new RgbDevice();
        d.Id = id;
        d.Type = (int)r.U32();
        d.Name = r.Str();
        if (v >= 1) d.Vendor = r.Str();
        d.Description = r.Str();
        d.Version = r.Str();
        r.Str(); r.Str();           // serial number and location: not needed, not kept
        int modes = r.U16();
        d.ActiveMode = (int)r.U32();
        for (int i = 0; i < modes; i++) d.Modes.Add(ParseMode(r, v));
        int zones = r.U16();
        for (int i = 0; i < zones; i++) d.Zones.Add(ParseZone(r, i, v));
        d.Leds = r.U16();
        for (int i = 0; i < d.Leds; i++) { r.Str(); if (v < 6) r.U32(); }
        d.Colors = new uint[r.U16()];
        for (int i = 0; i < d.Colors.Length; i++) d.Colors[i] = r.U32();
        if (v >= 5)
        {
            int names = r.U16();
            for (int i = 0; i < names; i++) r.Str();
            d.Flags = r.U32();
        }
        if (v >= 6) d.DisplayName = r.Str();
        return d;
    }

    static RgbMode ParseMode(Reader r, int v)
    {
        RgbMode m = new RgbMode();
        m.Name = r.Str();
        if (v < 6) m.Value = (int)r.U32();
        m.Flags = r.U32();
        m.SpeedMin = r.U32(); m.SpeedMax = r.U32();
        if (v >= 3) { m.BrightnessMin = r.U32(); m.BrightnessMax = r.U32(); }
        m.ColorsMin = r.U32(); m.ColorsMax = r.U32();
        m.Speed = r.U32();
        if (v >= 3) m.Brightness = r.U32();
        m.Direction = r.U32(); m.ColorMode = r.U32();
        m.Colors = new uint[r.U16()];
        for (int i = 0; i < m.Colors.Length; i++) m.Colors[i] = r.U32();
        return m;
    }

    static RgbZone ParseZone(Reader r, int index, int v)
    {
        RgbZone z = new RgbZone();
        z.Index = index;
        z.Name = r.Str();
        z.DisplayName = "";
        z.Type = (int)r.U32();
        z.LedsMin = (int)r.U32(); z.LedsMax = (int)r.U32(); z.Leds = (int)r.U32();
        ParseGrid(z, r, r.U16());
        if (v >= 4)
        {
            int segments = r.U16();
            for (int i = 0; i < segments; i++)
            {
                r.Str(); r.U32(); r.U32(); r.U32();
                if (v >= 6) { r.Skip(r.U16()); r.U32(); }
            }
        }
        if (v >= 5) z.Flags = r.U32();
        if (v >= 6)
        {
            z.ActiveMode = (int)r.U32();
            int modes = r.U16();
            for (int i = 0; i < modes; i++) z.Modes.Add(ParseMode(r, v));
            z.DisplayName = r.Str();
        }
        // flag 0: size only matters to effects; flag 1: size can be set
        z.Resizable = v >= 5 ? (z.Flags & 3) != 0 : z.LedsMin != z.LedsMax;
        return z;
    }

    static void ParseGrid(RgbZone z, Reader r, int size)
    {
        if (size < 8) { r.Skip(size); return; }
        uint height = r.U32(), width = r.U32();
        if ((ulong)height * width * 4 + 8 != (ulong)size || z.Leds > 65535) { r.Skip(size - 8); return; }
        z.Width = (int)width;
        z.Columns = new int[z.Leds];
        for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
            {
                uint led = r.U32();     // 0xFFFFFFFF: no key here
                if (led < z.Leds) z.Columns[led] = x;
            }
    }

    // Bounds-checked: a short or odd packet is an error, never a wrong reading.
    sealed class Reader
    {
        readonly byte[] b; int at;
        public Reader(byte[] data) { b = data; }
        void Need(int n) { if (n < 0 || n > b.Length - at) throw new RgbException(RgbFault.Other, "OpenRGB sent something GlassDeck can't read."); }
        public int U16() { Need(2); int x = BitConverter.ToUInt16(b, at); at += 2; return x; }
        public uint U32() { Need(4); uint x = BitConverter.ToUInt32(b, at); at += 4; return x; }
        public void Skip(int n) { Need(n); at += n; }
        public string Str()
        {
            int n = U16(); Need(n);
            string s = Encoding.UTF8.GetString(b, at, n); at += n;
            int end = s.IndexOf('\0');
            return end >= 0 ? s.Substring(0, end) : s;
        }
    }

    // ------------------------------------------------------------- packets
    // Sends a request and returns the reply, or null if the server acknowledged
    // it without one. Other packets (progress, log lines) can come in between.
    // A device's queue in OpenRGB 1.1 can sleep through a request until the next
    // one arrives, so an unanswered request is sent once more.
    byte[] Ask(uint device, uint id, uint replyId, byte[] data)
    {
        status = 0;
        for (int attempt = 0; attempt < 2; attempt++)
        {
            Send(device, id, data);
            byte[] reply = null;
            int until = Deadline(ReplyTimeoutMs);
            while (true)
            {
                Packet p = Read(until);
                if (p == null) break;
                if (p.Id == replyId && p.Device == device)
                {
                    reply = p.Data;
                    if (Protocol < 6) return reply;
                }
                else if (p.Id == Ack && p.Device == device)
                {
                    Reader a = new Reader(p.Data);
                    if (a.U32() == id) { status = a.U32(); return reply; }
                }
            }
            if (reply != null) return reply;
        }
        throw new RgbException(RgbFault.Timeout, "OpenRGB stopped answering.");
    }

    void Send(uint device, uint id, byte[] data)
    {
        byte[] p = new byte[16 + data.Length];
        p[0] = (byte)'O'; p[1] = (byte)'R'; p[2] = (byte)'G'; p[3] = (byte)'B';
        BitConverter.GetBytes(device).CopyTo(p, 4);
        BitConverter.GetBytes(id).CopyTo(p, 8);
        BitConverter.GetBytes((uint)data.Length).CopyTo(p, 12);
        data.CopyTo(p, 16);
        try { for (int sent = 0; sent < p.Length; ) sent += sock.Send(p, sent, p.Length - sent, SocketFlags.None); }
        catch (SocketException) { throw new RgbException(RgbFault.Dropped, "OpenRGB closed the connection."); }
    }

    // The next packet, or null if none has started by the deadline.
    Packet Read(int until)
    {
        byte[] h = new byte[16];
        if (!Fill(h, until, true)) return null;
        if (h[0] != 'O' || h[1] != 'R' || h[2] != 'G' || h[3] != 'B') throw new RgbException(RgbFault.NotOpenRgb, "Something other than OpenRGB answered.");
        uint size = BitConverter.ToUInt32(h, 12);
        if (size > MaxPacket) throw new RgbException(RgbFault.Other, "OpenRGB sent too much at once.");
        Packet p = new Packet();
        p.Device = BitConverter.ToUInt32(h, 4);
        p.Id = BitConverter.ToUInt32(h, 8);
        p.Data = new byte[size];
        Fill(p.Data, Deadline(ReplyTimeoutMs), false);
        if (p.Id == DetectionStarted || p.Id == DetectionProgress) Detecting = true;
        else if (p.Id == DetectionComplete) { Detecting = false; ListChanged = true; }
        else if (p.Id == DeviceListUpdated) ListChanged = true;
        else if (p.Id == SetServerName) ServerName = Encoding.UTF8.GetString(p.Data).TrimEnd('\0');
        return p;
    }

    // Polls instead of using receive timeouts: after one of those, Windows
    // leaves the socket in an undefined state.
    bool Fill(byte[] buf, int until, bool mayBeIdle)
    {
        int got = 0;
        while (got < buf.Length)
        {
            int left = unchecked(until - Environment.TickCount);
            try
            {
                if (left <= 0 || !sock.Poll(left * 1000, SelectMode.SelectRead))
                {
                    if (got == 0 && mayBeIdle) return false;
                    throw new RgbException(RgbFault.Timeout, "OpenRGB stopped in the middle of an answer.");
                }
                int n = sock.Receive(buf, got, buf.Length - got, SocketFlags.None);
                if (n == 0) throw new RgbException(RgbFault.Dropped, "OpenRGB closed the connection.");
                got += n;
            }
            catch (SocketException) { throw new RgbException(RgbFault.Dropped, "OpenRGB closed the connection."); }
        }
        return true;
    }

    static int Deadline(int ms) { return unchecked(Environment.TickCount + ms); }

    public void Dispose() { if (sock != null) sock.Close(); }
}

// One look at the lighting side of the PC. Nothing in here changes a light.
public sealed class RgbScan
{
    public DateTime At;             // UTC
    public int Port;
    public RgbFault Fault;
    public string Error = "";
    public string ServerName = "";
    public int Protocol;
    public bool Detecting;
    public bool OpenRgbRunning;
    public List<RgbDevice> Devices = new List<RgbDevice>();
    public List<RgbChip> Chips;     // null: couldn't be read
    public List<string> OtherPrograms = new List<string>();
}

public static class GlassDeckRgb
{
    static readonly object gate = new object();
    static bool scanning;
    static RgbScan last;

    public static RgbScan Last { get { lock (gate) return last; } }
    public static bool Scanning { get { lock (gate) return scanning; } }

    // Starts a scan on its own thread and returns at once, so a slow or stuck
    // OpenRGB never holds up the thread that answers the tablet.
    public static void StartScan(int port)
    {
        lock (gate)
        {
            if (scanning) return;
            scanning = true;
        }
        Thread t = new Thread(delegate()
        {
            RgbScan s = null;
            try { s = Scan(port); }
            finally { lock (gate) { if (s != null) last = s; scanning = false; } }
        });
        t.IsBackground = true;
        t.Name = "GlassDeck lighting scan";
        t.Start();
    }

    // Scans on the calling thread and keeps the result.
    public static void ScanNow(int port)
    {
        RgbScan s = Scan(port);
        lock (gate) last = s;
    }

    public static RgbScan Scan(int port)
    {
        RgbScan s = new RgbScan();
        s.Port = port;
        try
        {
            ReadPrograms(s);
            using (OpenRgbClient c = new OpenRgbClient())
            {
                try
                {
                    c.Connect(port, 3000);
                    s.Devices = c.GetDevices();
                    // extra detail only: the report still stands without it
                    try { s.Chips = c.GetChips(); } catch (RgbException) { }
                }
                finally { s.ServerName = c.ServerName; s.Protocol = c.Protocol; s.Detecting = c.Detecting; }
            }
        }
        catch (RgbException e) { s.Fault = e.Fault; s.Error = e.Message; }
        catch (Exception e) { s.Fault = RgbFault.Other; s.Error = e.Message; }
        s.At = DateTime.UtcNow;
        return s;
    }

    // Programs known to drive the same lights.
    static readonly string[] Rivals = { "gigabyte", "rgbfusion", "aorus", "signalrgb", "icue", "lightingservice", "armourycrate", "mysticlight" };

    static void ReadPrograms(RgbScan s)
    {
        foreach (Process p in Process.GetProcesses())
        {
            using (p)
            {
                string name;
                try { name = p.ProcessName; } catch (InvalidOperationException) { continue; }
                string n = name.ToLowerInvariant();
                if (n == "openrgb") s.OpenRgbRunning = true;
                bool rival = n == "gcc";
                foreach (string r in Rivals) if (n.Contains(r)) rival = true;
                if (rival && !s.OtherPrograms.Contains(name)) s.OtherPrograms.Add(name);
            }
        }
        s.OtherPrograms.Sort(StringComparer.OrdinalIgnoreCase);
    }
}
