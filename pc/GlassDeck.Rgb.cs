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
    const uint RgbResizeZone = 1000, RgbUpdateZoneLeds = 1051, RgbSetCustomMode = 1100, RgbUpdateMode = 1101, RgbUpdateZoneMode = 1103;
    const uint NoReply = 0xFFFFFFFF;
    const uint DetectionStarted = 101, DetectionProgress = 102, DetectionComplete = 103, GetHidInfo = 121;

    const uint ClientRgb = 1u << 0, ClientRequestLocal = 1u << 16;
    const uint ServerLocalClient = 1u << 16;

    sealed class Packet { public uint Device, Id; public byte[] Data; }

    Socket sock;
    uint status;                    // of the last acknowledged request; 0 is fine
    public int Protocol { get; private set; }
    public string ServerName { get; private set; }
    public bool Detecting { get; private set; }
    public bool LocalClient { get; private set; }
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
    public void UpdateZoneLeds(RgbDevice d, int zone, uint[] colors)
    {
        byte[] c = new byte[2 + colors.Length * 4];
        BitConverter.GetBytes((ushort)colors.Length).CopyTo(c, 0);
        for (int i = 0; i < colors.Length; i++) BitConverter.GetBytes(colors[i]).CopyTo(c, 2 + i * 4);
        Do(d.Id, RgbUpdateZoneLeds, Sized(Int(zone), c));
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
        r.Skip(r.U16() * 4);        // current colours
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
        r.Skip(r.U16());            // matrix map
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
        else if (p.Id == DetectionComplete) Detecting = false;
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

// Changes to the lights, one at a time on a thread of their own. Callers only
// queue work; what came of it shows in Busy, Error and the next scan.
public static class GlassDeckLights
{
    // How far the marker can walk. GIGABYTE's chip counts in steps of 32, 64,
    // 256, 512 and 1024, and few headers carry more than 256.
    public const int MarkerRoom = 256;
    const int MarkerIdleMs = 60000;

    const uint Red = 0x000000FF, DimBlue = 0x00400000;

    sealed class Job { public string Device, Zone; public int Leds, Marker; public uint Color; public bool Cancel; }

    // A header being counted by eye, and how it was before that.
    sealed class Before { public string Device, Zone; public int Leds, ZoneMode, DeviceMode, Touched; }

    static readonly object gate = new object();
    static readonly LinkedList<Job> jobs = new LinkedList<Job>();
    static Thread worker;
    static bool working;
    static string error = "";
    static volatile Before counting;
    static int port = 6742;

    public static bool Busy { get { lock (gate) return working || jobs.Count > 0; } }
    public static string Error { get { lock (gate) return error; } }
    // A header is being counted by eye, so its size isn't the real one now.
    public static bool Counting { get { return counting != null; } }

    // Sets how many LEDs a header has, then shows the board's current effect on
    // it. color is used when the board is in a mode with a colour per LED.
    public static void SetSize(int sdkPort, string device, string zone, int leds, uint color)
    {
        Job j = new Job(); j.Device = device; j.Zone = zone; j.Leds = leds; j.Color = color;
        Add(sdkPort, j);
    }

    // Lights LED number at (from 1) red and the ones before it blue.
    public static void ShowMarker(int sdkPort, string device, string zone, int at)
    {
        Job j = new Job(); j.Device = device; j.Zone = zone; j.Marker = Math.Max(1, Math.Min(MarkerRoom, at));
        Add(sdkPort, j);
    }

    // Puts the header back as it was before ShowMarker.
    public static void CancelMarker(int sdkPort)
    {
        Job j = new Job(); j.Cancel = true;
        Add(sdkPort, j);
    }

    static void Add(int sdkPort, Job j)
    {
        lock (gate)
        {
            port = sdkPort;
            // only the newest marker position matters
            if (j.Marker > 0 && jobs.Last != null && jobs.Last.Value.Marker > 0) jobs.RemoveLast();
            jobs.AddLast(j);
            if (worker == null)
            {
                worker = new Thread(Run);
                worker.IsBackground = true;
                worker.Name = "GlassDeck lights";
                worker.Start();
            }
            Monitor.Pulse(gate);
        }
    }

    static void Run()
    {
        while (true)
        {
            Job j; int p;
            lock (gate)
            {
                while (jobs.Count == 0)
                {
                    Monitor.Wait(gate, 5000);
                    // the tablet went away in the middle of counting
                    if (jobs.Count == 0 && counting != null && unchecked(Environment.TickCount - counting.Touched) > MarkerIdleMs)
                    {
                        Job c = new Job(); c.Cancel = true;
                        jobs.AddLast(c);
                    }
                }
                j = jobs.First.Value; jobs.RemoveFirst();
                p = port; working = true;
            }
            string failed = "";
            try
            {
                using (OpenRgbClient c = new OpenRgbClient()) { c.Connect(p, 3000); Work(c, j); }
            }
            catch (Exception e) { failed = e.Message; }
            // the caller sees the new sizes as soon as Busy ends
            if (j.Cancel) counting = null;
            if (j.Marker == 0) GlassDeckRgb.ScanNow(p);
            lock (gate) { error = failed; working = false; }
        }
    }

    static void Work(OpenRgbClient c, Job j)
    {
        RgbDevice d; RgbZone z;
        if (counting != null && (j.Cancel || j.Device != counting.Device || j.Zone != counting.Zone))
        {
            // leaving one header for another puts the first one back
            Before was = counting;
            counting = null;
            Find(c, was.Device, was.Zone, out d, out z);
            EndDirect(c, d, z, was);
            Find(c, was.Device, was.Zone, out d, out z);
            Resize(c, ref d, ref z, was.Leds);
            ShowCurrent(c, d, z, 0x00FFFFFF);
        }
        if (j.Cancel) return;

        Find(c, j.Device, j.Zone, out d, out z);
        if (!z.Resizable) throw new RgbException(RgbFault.Other, z.Name + " has a fixed number of LEDs.");
        if (j.Marker > 0)
        {
            if (counting == null)
            {
                Before n = new Before();
                n.Device = j.Device; n.Zone = j.Zone; n.Leds = z.Leds; n.ZoneMode = z.ActiveMode; n.DeviceMode = d.ActiveMode; n.Touched = Environment.TickCount;
                counting = n;
                Resize(c, ref d, ref z, Math.Min(MarkerRoom, z.LedsMax));
                StartDirect(c, d, z);
            }
            counting.Touched = Environment.TickCount;
            uint[] colors = new uint[z.Leds];
            for (int i = 0; i < colors.Length; i++) colors[i] = i == j.Marker - 1 ? Red : i < j.Marker - 1 ? DimBlue : 0;
            c.UpdateZoneLeds(d, z.Index, colors);
            return;
        }
        if (counting != null)
        {
            EndDirect(c, d, z, counting);
            counting = null;
            Find(c, j.Device, j.Zone, out d, out z);
        }
        Resize(c, ref d, ref z, j.Leds);
        ShowCurrent(c, d, z, j.Color);
    }

    static void Find(OpenRgbClient c, string device, string zone, out RgbDevice d, out RgbZone z)
    {
        foreach (RgbDevice x in c.GetDevices())
            if (x.Name == device)
                foreach (RgbZone y in x.Zones)
                    if (y.Name == zone) { d = x; z = y; return; }
        throw new RgbException(RgbFault.Other, "OpenRGB can't see " + zone + " on " + device + " right now.");
    }

    // Read back, because OpenRGB says yes to a size it doesn't take.
    static void Resize(OpenRgbClient c, ref RgbDevice d, ref RgbZone z, int leds)
    {
        if (z.Leds == leds) return;
        c.ResizeZone(d, z.Index, leds);
        string device = d.Name, zone = z.Name;
        for (int i = 0; i < 10; i++)
        {
            Find(c, device, zone, out d, out z);
            if (z.Leds == leds) return;
            Thread.Sleep(100);
        }
        throw new RgbException(RgbFault.Other, "OpenRGB kept " + zone + " at " + z.Leds + " LEDs.");
    }

    static int ModeNamed(List<RgbMode> modes, string name)
    {
        for (int i = 0; i < modes.Count; i++) if (modes[i].Name == name) return i;
        return -1;
    }

    static void StartDirect(OpenRgbClient c, RgbDevice d, RgbZone z)
    {
        int own = ModeNamed(z.Modes, "Direct"), all = ModeNamed(d.Modes, "Direct");
        if (own >= 0) c.UpdateZoneMode(d, z, own);      // the board's other lights keep theirs
        else if (all >= 0) c.UpdateMode(d, all);
        else c.SetCustomMode(d);
    }

    static void EndDirect(OpenRgbClient c, RgbDevice d, RgbZone z, Before was)
    {
        if (ModeNamed(z.Modes, "Direct") >= 0) c.UpdateZoneMode(d, z, was.ZoneMode < z.Modes.Count ? was.ZoneMode : -1);
        else if (was.DeviceMode >= 0 && was.DeviceMode < d.Modes.Count) c.UpdateMode(d, was.DeviceMode);
    }

    // A resized header stays dark until the board is told its effect again.
    static void ShowCurrent(OpenRgbClient c, RgbDevice d, RgbZone z, uint color)
    {
        if (z.Leds == 0 || d.ActiveMode < 0 || d.ActiveMode >= d.Modes.Count) return;
        bool own = z.ActiveMode >= 0 && z.ActiveMode < z.Modes.Count;
        if (own) c.UpdateZoneMode(d, z, z.ActiveMode); else c.UpdateMode(d, d.ActiveMode);
        if ((own ? z.Modes[z.ActiveMode] : d.Modes[d.ActiveMode]).ColorMode != 1) return;
        uint[] colors = new uint[z.Leds];
        for (int i = 0; i < colors.Length; i++) colors[i] = color;
        c.UpdateZoneLeds(d, z.Index, colors);
    }
}
