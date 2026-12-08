// Extra Display: streams one of this PC's monitors to the tablet as H.264.
// Compiled at start-up by Add-Type, so C# 5 only (Windows PowerShell 5.1).
//
// The wire format is in docs/DISPLAY.md section 11. Everything here runs on its own
// threads: the server's request loop only calls NewToken and Stop.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Security.Cryptography;
using System.Text;
using System.Threading;

/// One encoded picture, Annex-B. Key frames start with SPS and PPS.
public sealed class GlassDeckFrame
{
    public bool Key;
    public byte[] Data;
}

/// Reads ffmpeg's FLV output. FLV says how long each frame is, so a frame can
/// be sent as soon as it's complete instead of when the next one begins.
public sealed class GlassDeckFlv
{
    const int MaxTag = 8 * 1024 * 1024 - 1024;   // the tablet refuses messages over 8 MiB
    static readonly byte[] StartCode = { 0, 0, 0, 1 };
    readonly Stream input;
    bool started;
    byte[] headers;      // SPS and PPS with start codes
    int lengthSize = 4;

    public string Codec { get; private set; }

    public GlassDeckFlv(Stream s) { input = s; }

    bool Fill(byte[] b, int n)
    {
        int at = 0;
        while (at < n)
        {
            int r = input.Read(b, at, n - at);
            if (r <= 0) return false;
            at += r;
        }
        return true;
    }

    /// The next frame, or null when the stream ends.
    public GlassDeckFrame Next()
    {
        if (!started)
        {
            var h = new byte[13];   // file header, then the first "previous tag size"
            if (!Fill(h, 13)) return null;
            if (h[0] != 'F' || h[1] != 'L' || h[2] != 'V') throw new InvalidDataException("Not FLV");
            started = true;
        }
        var tag = new byte[11];
        while (Fill(tag, 11))
        {
            int size = tag[1] << 16 | tag[2] << 8 | tag[3];
            if (size > MaxTag) throw new InvalidDataException("Frame too big");
            var body = new byte[size + 4];   // with the trailing "previous tag size"
            if (!Fill(body, size + 4)) return null;
            if ((tag[0] & 0x1f) != 9 || size < 5) continue;        // not video
            if ((body[0] & 0x8f) != 7) throw new InvalidDataException("Not H.264");
            if (body[1] == 0) ReadConfig(body, 5, size);
            else if (body[1] == 1)
            {
                var f = ToAnnexB(body, 5, size);
                if (f != null) return f;
            }
        }
        return null;
    }

    // AVCDecoderConfigurationRecord
    void ReadConfig(byte[] b, int at, int end)
    {
        if (end - at < 7) throw new InvalidDataException("Short H.264 header");
        Codec = string.Format("avc1.{0:X2}{1:X2}{2:X2}", b[at + 1], b[at + 2], b[at + 3]);
        lengthSize = (b[at + 4] & 3) + 1;
        var o = new MemoryStream();
        int p = at + 5;
        for (int set = 0; set < 2; set++)      // SPS, then PPS
        {
            if (p >= end) throw new InvalidDataException("Short H.264 header");
            int count = set == 0 ? b[p] & 0x1f : b[p];
            p++;
            for (int i = 0; i < count; i++)
            {
                if (p + 2 > end) throw new InvalidDataException("Short H.264 header");
                int n = b[p] << 8 | b[p + 1];
                p += 2;
                if (p + n > end) throw new InvalidDataException("Short H.264 header");
                o.Write(StartCode, 0, 4);
                o.Write(b, p, n);
                p += n;
            }
        }
        headers = o.ToArray();
    }

    GlassDeckFrame ToAnnexB(byte[] b, int at, int end)
    {
        if (headers == null) throw new InvalidDataException("Frame before the H.264 header");
        bool key = false;
        var o = new MemoryStream(end - at + headers.Length + 64);
        int p = at;
        while (p + lengthSize <= end)
        {
            long n = 0;
            for (int i = 0; i < lengthSize; i++) n = n << 8 | b[p + i];
            p += lengthSize;
            if (n > end - p) throw new InvalidDataException("Broken frame");
            if (n == 0) continue;
            int type = b[p] & 0x1f;
            // our own SPS and PPS go in front of every key frame; AUDs aren't needed
            if (type != 7 && type != 8 && type != 9)
            {
                if (type == 5 && !key)
                {
                    key = true;
                    var before = o.ToArray();      // an SEI, say
                    o.SetLength(0);
                    o.Write(headers, 0, headers.Length);
                    o.Write(before, 0, before.Length);
                }
                o.Write(StartCode, 0, 4);
                o.Write(b, p, (int)n);
            }
            p += (int)n;
        }
        if (o.Length == 0) return null;
        return new GlassDeckFrame { Key = key, Data = o.ToArray() };
    }
}

/// A message from the tablet (docs/DISPLAY.md section 2). All kinds in one.
[DataContract]
public sealed class GlassDeckDisplayMessage
{
    [DataMember(Name = "t")] public string T;
    [DataMember(Name = "token")] public string Token;
    [DataMember(Name = "x")] public double X;
    [DataMember(Name = "y")] public double Y;
    [DataMember(Name = "dx")] public double DX;
    [DataMember(Name = "dy")] public double DY;
    [DataMember(Name = "buttons")] public double Buttons;
    [DataMember(Name = "id")] public double Id;
    [DataMember(Name = "phase")] public string Phase;
    [DataMember(Name = "code")] public double Code;
    [DataMember(Name = "down")] public bool Down;
    [DataMember(Name = "dropped")] public double Dropped;
    [DataMember(Name = "backlog")] public double Backlog;
    [DataMember(Name = "jitter_ms")] public double? Jitter;

    static readonly DataContractJsonSerializer Reader = new DataContractJsonSerializer(typeof(GlassDeckDisplayMessage));

    /// null for anything that isn't a JSON object of the right shape.
    public static GlassDeckDisplayMessage Parse(byte[] b, int n)
    {
        try
        {
            using (var ms = new MemoryStream(b, 0, n))
                return (GlassDeckDisplayMessage)Reader.ReadObject(ms);
        }
        catch (Exception) { return null; }
    }
}

/// Where a monitor is: on the desktop, and for Desktop Duplication.
public sealed class GlassDeckMonitor
{
    public string Device;                 // \\.\DISPLAY1
    public int X, Y, Width, Height;
    public int Adapter = -1, Output = -1; // DXGI indexes; -1 when Direct3D doesn't list it

    [ComImport, Guid("770aae78-f26f-4dba-a829-253c83d1b387"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDXGIFactory1
    {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        [PreserveSig] int EnumAdapters(uint i, out IDXGIAdapter a);
    }

    [ComImport, Guid("2411e7e1-12ac-4ccf-bd14-9798e8534dc0"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDXGIAdapter
    {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        [PreserveSig] int EnumOutputs(uint i, out IDXGIOutput o);
    }

    [ComImport, Guid("ae02eedb-c735-4690-8d52-5a8dc20213aa"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDXGIOutput
    {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        [PreserveSig] int GetDesc(out OutputDesc d);
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct OutputDesc
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device;
        public int Left, Top, Right, Bottom, Attached, Rotation;
        public IntPtr Monitor;
    }

    [DllImport("dxgi.dll")]
    static extern int CreateDXGIFactory1(ref Guid iid, out IDXGIFactory1 f);

    /// The monitor with this name as it is now, or null when it isn't there.
    public static GlassDeckMonitor At(string device)
    {
        GlassDeckScreens.DEVMODE d;
        if (!GlassDeckScreens.Current(device, out d)) return null;
        var m = new GlassDeckMonitor { Device = device, X = d.X, Y = d.Y, Width = d.Width, Height = d.Height };
        m.FindOutput();
        return m;
    }

    /// Finds the monitor's place in DXGI's lists, which is how ddagrab names it.
    public void FindOutput()
    {
        Adapter = Output = -1;
        IDXGIFactory1 f = null;
        try
        {
            var iid = typeof(IDXGIFactory1).GUID;
            if (CreateDXGIFactory1(ref iid, out f) != 0) return;
            IDXGIAdapter a;
            for (uint i = 0; i < 16 && f.EnumAdapters(i, out a) == 0; i++)
            {
                try
                {
                    IDXGIOutput o;
                    for (uint j = 0; j < 32 && a.EnumOutputs(j, out o) == 0; j++)
                    {
                        try
                        {
                            OutputDesc d;
                            if (o.GetDesc(out d) == 0 && d.Device == Device) { Adapter = (int)i; Output = (int)j; return; }
                        }
                        finally { Marshal.ReleaseComObject(o); }
                    }
                }
                finally { Marshal.ReleaseComObject(a); }
            }
        }
        catch (Exception) { }   // no Direct3D: gdigrab still works
        finally { if (f != null) Marshal.ReleaseComObject(f); }
    }

    /// ffmpeg command lines for this monitor, best first. {rate}, {max} and
    /// {buf} are filled in when the encoder starts.
    public string[] Pipelines(int fps)
    {
        const string quiet = "-hide_banner -loglevel error -nostdin ";
        const string rates = " -b:v {rate}k -maxrate {max}k -bufsize {buf}k";
        string end = string.Format(" -bf 0 -g {0} -fps_mode passthrough -an -flush_packets 1 -f flv -flvflags no_duration_filesize pipe:1", fps * 2);
        const string nvenc = " -c:v h264_nvenc -preset p1 -tune ull -zerolatency 1 -delay 0 -rc vbr -profile:v high";
        const string x264 = " -c:v libx264 -preset ultrafast -tune zerolatency -profile:v high"
            + " -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv";
        const string yuv = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p";
        var list = new List<string>();
        if (Adapter >= 0)
        {
            string grab = string.Format("-init_hw_device d3d11va=gd:{0} -filter_hw_device gd -filter_complex \"ddagrab=output_idx={1}:framerate={2}:draw_mouse=1", Adapter, Output, fps);
            list.Add(quiet + grab + "[v]\" -map \"[v]\"" + nvenc + rates + end);
            list.Add(quiet + grab + ",hwdownload,format=bgra," + yuv + "[v]\" -map \"[v]\"" + x264 + rates + end);
        }
        // software capture is slow, so it gets at most 30 pictures a second
        list.Add(quiet + string.Format("-f gdigrab -framerate {0} -draw_mouse 1 -offset_x {1} -offset_y {2} -video_size {3}x{4} -i desktop -vf {5}",
            Math.Min(fps, 30), X, Y, Width & ~1, Height & ~1, yuv) + x264 + rates + end);
        return list.ToArray();
    }
}

/// Which way of capturing to use, best first (0). Outlives a connection. One that
/// worked gets 15 s to recover, and after a fallback the best is tried again.
public sealed class GlassDeckChoice
{
    const long Patience = 15000, FirstWait = 30000;
    readonly object gate = new object();
    int current, worked = -1;
    long workedAt, retryAt, wait = FirstWait;

    public int Current { get { lock (gate) return current; } }
    public bool EverWorked { get; private set; }

    /// This one gave a picture.
    public void Worked(int which, long now)
    {
        lock (gate)
        {
            if (which != current) return;      // the last pictures of one we've left
            EverWorked = true;
            workedAt = now;
            if (worked == current) return;
            worked = current;
            if (current == 0) wait = FirstWait; else retryAt = now + wait;
        }
    }

    /// It ended without a picture. since = when this connection began.
    public void Failed(int which, int count, long since, long now)
    {
        lock (gate)
        {
            if (which != current) return;
            // Windows asks for permission, or the screen is locked: the others fail too
            if (worked == current && now - Math.Max(workedAt, since) < Patience) return;
            current = (current + 1) % count;
        }
    }

    /// True when a fallback has run long enough: the encoder has to start again,
    /// with the best one. Each time it doesn't help, the next wait is twice as long.
    public bool TryBest(long now)
    {
        lock (gate)
        {
            if (current == 0 || worked != current || now < retryAt) return false;
            current = 0;
            worked = -1;
            wait *= 2;
            return true;
        }
    }
}

/// The stream of one monitor: the TCP port, its tokens, and the tablet that is
/// watching. Ends by itself when the tablet has been gone for 10 seconds.
public sealed class GlassDeckStream
{
    internal const int TokenSeconds = 30, SilentSeconds = 10, ReleaseSeconds = 5;
    const int MaxHandshakes = 4;

    readonly object gate = new object();
    readonly TcpListener listener;
    readonly Dictionary<string, long> tokens = new Dictionary<string, long>();
    readonly Stopwatch clock = Stopwatch.StartNew();
    GlassDeckViewer viewer;
    long goneAt;          // when the stream ends if no tablet connects
    long expected;        // a tablet with a new token may connect until then
    int handshakes;
    bool stopped;

    internal readonly string Ffmpeg;
    internal readonly ManualResetEvent Ready = new ManualResetEvent(false);   // there is a monitor to show
    internal readonly GlassDeckChoice Choice = new GlassDeckChoice();
    internal readonly GlassDeckInput Input = new GlassDeckInput();
    readonly GlassDeckVirtualMonitor screen;
    readonly int fps;
    GlassDeckMonitor target;

    public int Width { get; private set; }
    public int Height { get; private set; }
    public int Port { get; private set; }
    /// Why it ended, or what the encoder said last. For the server's own log.
    public string LastError { get; internal set; }

    /// Streams a monitor that is already there.
    public GlassDeckStream(string ffmpeg, GlassDeckMonitor m, int rate, int port) : this(ffmpeg, rate, port)
    {
        SetTarget(m);
        Begin();
    }

    /// Adds a virtual monitor and streams that. Returns at once: the tablet can
    /// connect while Windows is still adding the monitor.
    public GlassDeckStream(string ffmpeg, int width, int height, int rate, int port) : this(ffmpeg, rate, port)
    {
        Width = width; Height = height;
        screen = new GlassDeckVirtualMonitor();
        screen.Lost = delegate () { Stop("The extra display was removed on the PC."); };
        Begin();
        Spawn(delegate ()
        {
            try { SetTarget(screen.Start(width, height, rate)); }
            catch (OperationCanceledException) { }
            catch (Exception e) { Stop(e is InvalidOperationException ? e.Message : "The PC couldn't add the extra display."); LastError = e.ToString(); }
        }, "GlassDeck display monitor");
    }

    GlassDeckStream(string ffmpeg, int rate, int port)
    {
        Ffmpeg = ffmpeg; fps = rate;
        listener = Listen(port);
        Port = ((IPEndPoint)listener.LocalEndpoint).Port;
        goneAt = Now + TokenSeconds * 1000;
    }

    // Windows can keep the port for a moment after the last display: until every
    // connection it accepted is gone. Waits at most about 2.5 s, because the fan
    // curves run on the calling thread and their guard steps in after 3.
    static TcpListener Listen(int port)
    {
        for (int tries = 40; ; tries--)
        {
            var l = new TcpListener(IPAddress.Any, port);
            l.ExclusiveAddressUse = true;
            try { l.Start(4); return l; }
            catch (SocketException e)
            {
                l.Stop();
                if (e.SocketErrorCode != SocketError.AddressAlreadyInUse && e.SocketErrorCode != SocketError.AccessDenied) throw;
                if (tries == 0) throw new InvalidOperationException("Another program on the PC is using port " + port + ", which Extra Display needs. Try again in a moment, or restart the PC.");
            }
            Thread.Sleep(50);
        }
    }

    void SetTarget(GlassDeckMonitor m)
    {
        if (m == null) throw new InvalidOperationException("The monitor isn't there.");
        lock (gate) { target = m; Width = m.Width; Height = m.Height; }
        Input.SetArea(m.X, m.Y, m.Width, m.Height);
        Ready.Set();
    }

    internal string[] Pipelines() { lock (gate) return target.Pipelines(fps); }

    // Tao can move the display, or change its size, in Windows' settings
    void Follow()
    {
        GlassDeckMonitor old, now;
        lock (gate) old = target;
        GlassDeckScreens.DEVMODE d;
        if (old == null || !GlassDeckScreens.Current(old.Device, out d)) return;
        if (d.X == old.X && d.Y == old.Y && d.Width == old.Width && d.Height == old.Height) return;
        if ((now = GlassDeckMonitor.At(old.Device)) == null) return;
        SetTarget(now);
        GlassDeckViewer v;
        lock (gate) v = viewer;
        if (v != null) v.MonitorChanged();
    }

    void Begin()
    {
        Spawn(AcceptLoop, "GlassDeck display accept");
        Spawn(WatchLoop, "GlassDeck display watch");
    }

    internal long Now { get { return clock.ElapsedMilliseconds; } }
    internal long Micros { get { return (long)(clock.ElapsedTicks * (1000000.0 / Stopwatch.Frequency)); } }
    public bool Running { get { lock (gate) return !stopped; } }
    public bool Watching { get { lock (gate) return viewer != null; } }

    internal static void Spawn(ThreadStart run, string name)
    {
        // an exception on a bare thread would end the whole server
        var t = new Thread(delegate () { try { run(); } catch (Exception) { } });
        t.IsBackground = true;
        t.Name = name;
        t.Start();
    }

    /// A random, single-use token; the tablet has 30 s to connect with it.
    public string NewToken()
    {
        var b = new byte[32];
        using (var r = RandomNumberGenerator.Create()) r.GetBytes(b);
        string t = BitConverter.ToString(b).Replace("-", "").ToLowerInvariant();
        lock (gate)
        {
            if (stopped) throw new InvalidOperationException("The display has stopped.");
            tokens.Clear();       // one tablet: a newer token replaces an unused one
            tokens[t] = Now + TokenSeconds * 1000;
            expected = Now + TokenSeconds * 1000;
            goneAt = Math.Max(goneAt, expected);
        }
        return t;
    }

    bool TakeToken(string t)
    {
        if (t == null) return false;
        lock (gate)
        {
            long until;
            if (stopped || !tokens.TryGetValue(t, out until)) return false;
            tokens.Remove(t);
            return Now < until;
        }
    }

    void AcceptLoop()
    {
        while (true)
        {
            TcpClient c;
            try { c = listener.AcceptTcpClient(); }
            catch (Exception)
            {
                if (!Running) return;
                Thread.Sleep(100);
                continue;
            }
            if (Interlocked.Increment(ref handshakes) > MaxHandshakes)
            {
                Interlocked.Decrement(ref handshakes);
                c.Close();
                continue;
            }
            var client = c;
            Spawn(delegate () { Welcome(client); }, "GlassDeck display tablet");
        }
    }

    void Welcome(TcpClient c)
    {
        GlassDeckViewer v = null, old = null;
        try
        {
            bool ok;
            try { ok = TakeToken(ReadToken(c)); }
            catch (Exception) { ok = false; }
            finally { Interlocked.Decrement(ref handshakes); }
            if (!ok) return;
            v = new GlassDeckViewer(this, c);
            lock (gate)
            {
                if (stopped) return;
                old = viewer;
                viewer = v;
                expected = 0;
            }
            if (old != null) old.Close("The display was opened again.");
            v.Run();              // until it disconnects
        }
        finally
        {
            if (v != null)
            {
                v.Close(null);
                lock (gate)
                {
                    if (viewer == v) { viewer = null; goneAt = Math.Max(expected, Now + SilentSeconds * 1000); }
                }
            }
            else c.Close();
        }
    }

    // {"token":"..."} and a newline, within 5 s and 256 bytes
    string ReadToken(TcpClient c)
    {
        var s = c.GetStream();
        var b = new byte[256];
        long until = Now + 5000;
        for (int n = 0; n < b.Length; n++)
        {
            int left = (int)(until - Now);
            if (left <= 0) return null;
            s.ReadTimeout = left;
            if (s.Read(b, n, 1) != 1) return null;
            if (b[n] != '\n') continue;
            var m = GlassDeckDisplayMessage.Parse(b, n);
            return m == null ? null : m.Token;
        }
        return null;
    }

    void WatchLoop()
    {
        for (int turn = 1; Running; turn++)
        {
            Thread.Sleep(100);
            if (turn % 10 == 0) Follow();
            GlassDeckViewer v;
            bool silent;
            lock (gate)
            {
                v = viewer;
                silent = v != null && Now - v.Heard >= SilentSeconds * 1000;
                // it's on its way back: only its old connection ends
                if (silent && Now < expected) viewer = null;
            }
            if (v == null) StopIf("The tablet disconnected.", delegate () { return viewer == null && Now >= goneAt; });
            else
            {
                if (silent)
                {
                    const string why = "The tablet stopped answering.";
                    StopIf(why, delegate () { return viewer == v && Now >= expected; });
                    v.Close(why);
                }
                else
                {
                    // gone quiet in the middle of a drag: let go before giving up
                    if (Now - v.Heard >= ReleaseSeconds * 1000) Input.ReleaseAll(); else Input.KeepTouches();
                    v.Tick();
                }
            }
        }
    }

    /// Ends the stream; the reason goes to the tablet as it is.
    public void Stop(string reason) { StopIf(reason, null); }

    // still is asked under the lock: a tablet may have come back just now
    void StopIf(string reason, Func<bool> still)
    {
        GlassDeckViewer v;
        lock (gate)
        {
            if (stopped || (still != null && !still())) return;
            stopped = true;
            v = viewer;
            viewer = null;
            tokens.Clear();
            if (LastError == null) LastError = reason;
        }
        try { listener.Stop(); } catch (Exception) { }
        if (v != null) v.Close(reason);
        if (screen != null) Spawn(screen.Stop, "GlassDeck display removal");
    }
}

/// One connected tablet, with its own encoder: a new connection always starts
/// with a key frame, and nothing is encoded while nobody watches.
sealed class GlassDeckViewer
{
    const int MaxQueued = 4;              // frames waiting for the network
    const int MaxMessage = 4096;
    const int GoodbyeMs = 1500;           // for the last message, before the connection is cut
    static readonly int[] Tiers = { 3000, 5000, 8000, 12000, 20000 };   // kbit/s, as on Linux

    readonly GlassDeckStream owner;
    readonly TcpClient tcp;
    readonly NetworkStream net;
    readonly object gate = new object();
    readonly Queue<byte[]> control = new Queue<byte[]>();
    readonly Queue<byte[]> frames = new Queue<byte[]>();
    Process encoder;
    bool closed, restart, needKey = true, live;   // live = this encoder has sent a frame
    string config;                                // the last config message
    GlassDeckFrame lastKey;
    long heard, lastFrame, lastSent, encoderAt, tierAt;
    int tier = 2, bad, good;
    double dropped;

    internal GlassDeckViewer(GlassDeckStream o, TcpClient c)
    {
        owner = o; tcp = c;
        tcp.NoDelay = true;
        tcp.SendBufferSize = 256 * 1024;
        net = tcp.GetStream();
        net.ReadTimeout = Timeout.Infinite;
        heard = lastFrame = lastSent = encoderAt = tierAt = o.Now;
    }

    readonly ManualResetEvent hungUp = new ManualResetEvent(false);   // the tablet closed its side

    internal long Heard { get { return Interlocked.Read(ref heard); } }

    internal void Run()
    {
        GlassDeckStream.Spawn(SendLoop, "GlassDeck display send");
        GlassDeckStream.Spawn(EncodeLoop, "GlassDeck display encode");
        var head = new byte[4];
        var body = new byte[MaxMessage];
        try
        {
            while (Fill(head, 4))
            {
                long n = (long)head[0] << 24 | (long)head[1] << 16 | (long)head[2] << 8 | head[3];
                if (n == 0 || n > MaxMessage || !Fill(body, (int)n)) return;
                Interlocked.Exchange(ref heard, owner.Now);
                var m = GlassDeckDisplayMessage.Parse(body, (int)n);
                if (m != null) Handle(m);
            }
        }
        catch (IOException) { }
        catch (ObjectDisposedException) { }
        finally { hungUp.Set(); }
    }

    bool Fill(byte[] b, int n)
    {
        int at = 0;
        while (at < n)
        {
            int r = net.Read(b, at, n - at);
            if (r <= 0) return false;
            at += r;
        }
        return true;
    }

    void Handle(GlassDeckDisplayMessage m)
    {
        if (m.T == "keyframe")
        {
            // ffmpeg can't be asked for a key frame; a new encoder starts with one
            lock (gate) if (live && owner.Now - encoderAt > 2000) Restart();
        }
        else if (m.T == "stats") Adapt(m);
        else
        {
            // not from a connection that was just replaced: its releases are done
            lock (gate) if (!closed) owner.Input.Handle(m);
        }
    }

    // Same rules as agent/crates/gd-mod-display/src/abr.rs: down after two bad
    // reports, up after five clean ones, never twice within 10 s.
    void Adapt(GlassDeckDisplayMessage m)
    {
        lock (gate)
        {
            bool struggling = m.Backlog >= 3 || m.Dropped > dropped || (m.Jitter.HasValue && m.Jitter.Value >= 15);
            dropped = m.Dropped;
            if (struggling) { bad++; good = 0; } else { good++; bad = 0; }
            if (owner.Now - tierAt < 10000) return;
            if (bad >= 2) SetTier(tier - 1);
            else if (good >= 5) SetTier(tier + 1);
        }
    }

    void SetTier(int t)
    {
        bad = good = 0;
        if (t < 0 || t >= Tiers.Length || t == tier) return;
        tier = t;
        tierAt = owner.Now;
        Restart();
    }

    // Under the lock.
    void Restart()
    {
        restart = true;
        Kill(encoder);
    }

    internal void MonitorChanged()
    {
        // an old picture of another size is no use while the new one comes
        lock (gate) { lastKey = null; if (encoder != null) Restart(); }
    }

    static void Kill(Process p)
    {
        if (p != null) try { p.Kill(); } catch (Exception) { }
    }

    /// Ten times a second, from the stream's watch thread.
    internal void Tick()
    {
        lock (gate)
        {
            if (closed) return;
            long now = owner.Now;
            // an encoder that hangs, or never starts
            if (encoder != null && now - Math.Max(lastFrame, encoderAt) > 6000) Kill(encoder);
            // Between encoders (Windows asks for permission, a mode change), the
            // last key frame keeps the tablet's picture and connection alive.
            if (!live && lastKey != null && now - lastSent > 1500 && frames.Count == 0) Queue(lastKey);
            // Before the first picture there's nothing to repeat. The tablet skips
            // types it doesn't know, but hears that the PC is busy with it.
            if (lastKey == null && now - lastSent > 1500 && control.Count == 0)
            {
                control.Enqueue(new byte[] { 0, 0, 0, 1, 0 });
                lastSent = now;
                Monitor.PulseAll(gate);
            }
            if (live && owner.Choice.TryBest(now)) Restart();
        }
    }

    // Under the lock.
    void Queue(GlassDeckFrame f)
    {
        var b = new byte[13 + f.Data.Length];
        PutLength(b, 9 + f.Data.Length);
        b[4] = (byte)(f.Key ? 2 : 3);
        long t = owner.Micros;
        for (int i = 0; i < 8; i++) b[5 + i] = (byte)(t >> (56 - 8 * i));
        Buffer.BlockCopy(f.Data, 0, b, 13, f.Data.Length);
        frames.Enqueue(b);
        lastSent = owner.Now;
        Monitor.PulseAll(gate);
    }

    static void PutLength(byte[] b, int n)
    {
        b[0] = (byte)(n >> 24); b[1] = (byte)(n >> 16); b[2] = (byte)(n >> 8); b[3] = (byte)n;
    }

    static byte[] Json(byte type, string json)
    {
        var j = Encoding.UTF8.GetBytes(json);
        var b = new byte[5 + j.Length];
        PutLength(b, 1 + j.Length);
        b[4] = type;
        Buffer.BlockCopy(j, 0, b, 5, j.Length);
        return b;
    }

    void Push(GlassDeckFrame f, string newCodec)
    {
        lock (gate)
        {
            if (closed || restart) return;
            lastFrame = owner.Now;
            if (!live && !f.Key) return;
            live = true;
            if (f.Key)
            {
                string c = string.Format("{{\"codec\":\"{0}\",\"width\":{1},\"height\":{2}}}", newCodec, owner.Width, owner.Height);
                if (c != config) { config = c; control.Enqueue(Json(1, c)); }
                lastKey = f;
                needKey = false;
                frames.Clear();           // whatever still waits is older than this
            }
            else if (needKey) return;
            else if (frames.Count >= MaxQueued)
            {
                // the network is slower than the encoder: skip to a key frame
                frames.Clear();
                needKey = true;
                if (owner.Now - encoderAt > 3000)
                {
                    if (tier > 0) SetTier(tier - 1); else Restart();
                }
                return;
            }
            Queue(f);
        }
    }

    void SendLoop()
    {
        try
        {
            while (true)
            {
                byte[] b;
                lock (gate)
                {
                    while (!closed && control.Count == 0 && frames.Count == 0) Monitor.Wait(gate);
                    if (control.Count > 0) b = control.Dequeue();
                    else if (closed) break;
                    else b = frames.Dequeue();
                }
                net.Write(b, 0, b.Length);
            }
            // let the last message out before the connection closes
            tcp.Client.Shutdown(SocketShutdown.Send);
            hungUp.WaitOne(GoodbyeMs);
        }
        catch (Exception) { }
        finally { Cut(); }
    }

    // Ends the connection now. A normal close waits for the tablet in the
    // background, and a tablet that lost its Wi-Fi would keep the port taken.
    void Cut()
    {
        try { tcp.LingerState = new LingerOption(true, 0); } catch (Exception) { }
        tcp.Close();
    }

    /// Says goodbye (when there is something to say) and closes.
    internal void Close(string reason)
    {
        lock (gate)
        {
            if (closed) return;
            closed = true;
            frames.Clear();
            control.Clear();
            if (reason != null) control.Enqueue(Json(5, "{\"reason\":\"" + reason.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"}"));
            Kill(encoder);
            owner.Input.ReleaseAll();
            Monitor.PulseAll(gate);
        }
        // a tablet that doesn't read can't hold the connection open
        GlassDeckStream.Spawn(delegate () { Thread.Sleep(GoodbyeMs); Cut(); }, "GlassDeck display close");
    }

    Process Start(int pipeline, string[] pipelines)
    {
        lock (gate)
        {
            restart = false;
            live = false;
            if (closed) return null;
            int kbps = Tiers[tier];
            var i = new ProcessStartInfo(owner.Ffmpeg, pipelines[pipeline % pipelines.Length]
                .Replace("{rate}", kbps.ToString()).Replace("{max}", (kbps * 3 / 2).ToString()).Replace("{buf}", Math.Max(kbps / 4, 500).ToString()));
            i.UseShellExecute = false;
            i.CreateNoWindow = true;
            i.RedirectStandardOutput = true;
            i.RedirectStandardError = true;
            encoderAt = owner.Now;
            var p = new Process { StartInfo = i };
            p.ErrorDataReceived += delegate (object s, DataReceivedEventArgs e) { if (!string.IsNullOrEmpty(e.Data)) owner.LastError = e.Data; };
            p.Start();
            p.BeginErrorReadLine();
            encoder = p;
            return p;
        }
    }

    void EncodeLoop()
    {
        while (!owner.Ready.WaitOne(200)) lock (gate) if (closed) return;
        long since = owner.Now;
        lock (gate) lastFrame = since;
        while (true)
        {
            bool any = false;
            Process p = null;
            var pipelines = owner.Pipelines();
            int pipeline = owner.Choice.Current;
            try
            {
                p = Start(pipeline, pipelines);
                if (p == null) return;
                var flv = new GlassDeckFlv(p.StandardOutput.BaseStream);
                GlassDeckFrame f;
                while ((f = flv.Next()) != null)
                {
                    any = true;
                    owner.Choice.Worked(pipeline, owner.Now);
                    Push(f, flv.Codec);
                }
            }
            catch (Exception e) { owner.LastError = e.Message; }
            bool wanted;
            lock (gate)
            {
                encoder = null;
                live = false;
                needKey = true;
                wanted = restart;
                if (closed) wanted = true;
            }
            if (p != null) { Kill(p); p.Dispose(); }
            lock (gate) if (closed) return;
            if (wanted) continue;
            // No picture for a minute (20 s if there never was one): give up.
            if (owner.Now - lastFrame > (owner.Choice.EverWorked ? 60000 : 20000))
            {
                owner.Stop("The PC couldn't capture its screen.");
                return;
            }
            if (!any) owner.Choice.Failed(pipeline, pipelines.Length, since, owner.Now);
            Thread.Sleep(any ? 200 : 400);
        }
    }
}
