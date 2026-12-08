// Lighting: what each light should look like, and the one thread that changes
// lights. Compiled together with GlassDeck.Rgb.cs, so this stays C# 5 too.
using System;
using System.Collections.Generic;
using System.Threading;

// How one part of the lighting should look. A part is a whole device, or on a
// motherboard one header.
public sealed class RgbLook
{
    public string Device;
    public string Zone = "";        // "": the whole device; "*": the board's lights that aren't resizable headers
    public string Effect = "static"; // off, static, breathing, cycle, rainbow, wave
    public uint Color;              // 0x00BBGGRR
    public int Brightness = 100, Speed = 50;    // 0 to 100

    public bool SameAs(RgbLook o)
    {
        return Device == o.Device && Zone == o.Zone && Effect == o.Effect && Color == o.Color && Brightness == o.Brightness && Speed == o.Speed;
    }
}

// Which effects a part can show, and what each of them is made of.
public static class RgbEffects
{
    public static readonly string[] All = { "off", "static", "breathing", "cycle", "rainbow", "wave" };

    // OpenRGB's drivers don't agree on names. Compared without case and spaces.
    static string[] BuiltInNames(string effect)
    {
        switch (effect)
        {
            case "off": return new string[] { "off" };
            case "static": return new string[] { "static", "solid", "solidcolor" };
            case "breathing": return new string[] { "breathing", "breath", "breathe", "pulse" };
            case "cycle": return new string[] { "colorcycle", "spectrumcycle", "spectrum", "cycle" };
            case "rainbow": return new string[] { "rainbowwave", "rainbow" };
            case "wave": return new string[] { "wave" };
            default: return new string[0];
        }
    }

    public static int BuiltIn(List<RgbMode> modes, string effect)
    {
        foreach (string want in BuiltInNames(effect))
            for (int i = 0; i < modes.Count; i++)
                if (modes[i].Name.Replace(" ", "").Replace("_", "").Replace("-", "").ToLowerInvariant() == want) return i;
        return -1;
    }

    // Direct shows colours without saving them. A mode that saves by itself
    // would wear out the device's memory if it were sent many times a second.
    public static int Direct(List<RgbMode> modes)
    {
        for (int i = 0; i < modes.Count; i++)
            if (modes[i].Name == "Direct" && modes[i].Has(RgbMode.HasLedColors) && !modes[i].Has(RgbMode.SavesItself)) return i;
        return -1;
    }

    // "" for one part, or the headers of a board whose zones have effects of their own.
    public static string[] Parts(RgbDevice d)
    {
        List<string> keys = new List<string>();
        bool rest = false;
        if (d.TypeName == "motherboard")
            foreach (RgbZone z in d.Zones)
            {
                if (z.Modes.Count == 0) return new string[] { "" };
                if (z.Resizable) keys.Add(z.Name); else rest = true;
            }
        if (keys.Count == 0) return new string[] { "" };
        if (rest) keys.Add("*");
        return keys.ToArray();
    }

    public static List<RgbZone> Zones(RgbDevice d, string part)
    {
        List<RgbZone> list = new List<RgbZone>();
        foreach (RgbZone z in d.Zones)
            if (part == "" || (part == "*" ? !z.Resizable : z.Name == part)) list.Add(z);
        return list;
    }

    public static int Leds(RgbDevice d, string part)
    {
        int n = 0;
        foreach (RgbZone z in Zones(d, part)) n += z.Leds;
        return n;
    }

    static List<RgbMode> Modes(RgbDevice d, string part)
    {
        if (part == "") return d.Modes;
        List<RgbZone> z = Zones(d, part);
        return z.Count > 0 ? z[0].Modes : new List<RgbMode>();
    }

    // Software effects. Not for the board's own lights: the chip has no direct
    // way to those, so every picture would restart an effect.
    static bool CanStream(RgbDevice d, string part) { return part != "*" && Direct(Modes(d, part)) >= 0; }
    // an effect that moves along the LEDs; a header at 0 will have some later
    static bool CanMove(RgbDevice d, string part) { return CanStream(d, part) && ((part != "" && Leds(d, part) == 0) || Leds(d, part) > 1); }

    public static string[] Available(RgbDevice d, string part)
    {
        List<string> list = new List<string>();
        List<RgbMode> modes = Modes(d, part);
        foreach (string e in All)
        {
            bool can = BuiltIn(modes, e) >= 0;
            if (e == "off") can = can || BuiltIn(modes, "static") >= 0 || Direct(modes) >= 0;
            else if (e == "static") can = can || Direct(modes) >= 0;
            else if (e == "rainbow" || e == "wave") can = can || CanMove(d, part);
            else can = can || CanStream(d, part);
            if (can) list.Add(e);
        }
        return list.ToArray();
    }

    // True if GlassDeck has to draw this effect itself.
    public static bool IsSoftware(RgbDevice d, string part, string effect, int brightness)
    {
        if (effect == "off" || effect == "static") return false;
        int m = BuiltIn(Modes(d, part), effect);
        if (m < 0) return true;
        // built-in waves come in the maker's colours, not the chosen one
        if (effect == "wave") return CanMove(d, part);
        // these take no colour, so only the mode itself can dim them
        if (effect == "cycle" || effect == "rainbow")
            return brightness < 100 && !Modes(d, part)[m].Has(RgbMode.HasBrightness) && (effect == "cycle" ? CanStream(d, part) : CanMove(d, part));
        return false;
    }

    public static bool UsesColor(string effect) { return effect == "static" || effect == "breathing" || effect == "wave"; }

    public static uint Dim(uint color, double level)
    {
        level = Math.Max(0, Math.Min(1, level));
        uint r = (uint)Math.Round((color & 0xFF) * level), g = (uint)Math.Round((color >> 8 & 0xFF) * level), b = (uint)Math.Round((color >> 16 & 0xFF) * level);
        return r | g << 8 | b << 16;
    }

    // turn: 0 to 1 around the colour wheel, any whole number added
    public static uint Hue(double turn)
    {
        double h = (turn - Math.Floor(turn)) * 6;
        double r = Math.Abs(h - 3) - 1, g = 2 - Math.Abs(h - 2), b = 2 - Math.Abs(h - 4);
        return Channel(r) | Channel(g) << 8 | Channel(b) << 16;
    }
    static uint Channel(double x) { return (uint)Math.Round(Math.Max(0, Math.Min(1, x)) * 255); }

    // Where each LED sits along the part, 0 to 1.
    public static double[] Places(List<RgbZone> zones)
    {
        List<double> at = new List<double>();
        foreach (RgbZone z in zones)
            for (int i = 0; i < z.Leds; i++)
                at.Add(z.Columns != null && z.Width > 0 ? (double)z.Columns[i] / z.Width : (double)i / z.Leds);
        return at.ToArray();
    }

    // The colours of a part at one moment. Every part uses the same clock, so
    // parts with the same effect and speed stay in step.
    public static uint[] Draw(RgbLook look, double[] places, double seconds)
    {
        uint[] c = new uint[places.Length];
        double bright = look.Brightness / 100.0;
        double turn = seconds / (20 * Math.Pow(0.1, look.Speed / 100.0));   // 20 s a round, down to 2
        uint own = Dim(look.Color, bright);
        double breath = Math.Pow(0.5 - 0.5 * Math.Cos(2 * Math.PI * turn * 2), 2);
        for (int i = 0; i < c.Length; i++)
        {
            switch (look.Effect)
            {
                case "off": break;
                case "breathing": c[i] = Dim(own, breath); break;
                case "cycle": c[i] = Dim(Hue(turn), bright); break;
                case "rainbow": c[i] = Dim(Hue(turn - places[i]), bright); break;
                case "wave": c[i] = Dim(own, 0.06 + 0.94 * Math.Pow(0.5 + 0.5 * Math.Cos(2 * Math.PI * (turn * 2 - places[i])), 3)); break;
                default: c[i] = own; break;
            }
        }
        return c;
    }
}

// Changes to the lights, one at a time on a thread of their own. Callers only
// queue work; what came of it shows in Busy, Error and the next scan.
// While there are looks to keep up, it stays connected to OpenRGB, draws the
// software effects, and shows everything again when OpenRGB comes back.
public static class GlassDeckLights
{
    // How far the marker can walk. GIGABYTE's chip counts in steps of 32, 64,
    // 256, 512 and 1024, and few headers carry more than 256.
    public const int MarkerRoom = 256;
    const int MarkerIdleMs = 60000;
    const int FrameMs = 50, RetryMs = 5000, SettleMs = 1500;
    const int SecondTryMs = 10000;  // after a wake, for USB devices that are late
    const int MaxMissed = 40;       // pictures in a row OpenRGB may leave unanswered

    const uint Red = 0x000000FF, DimBlue = 0x00400000;

    sealed class Job { public string Device, Zone; public int Leds, Marker; public uint Color; public bool Cancel; public RgbLook[] Looks; }

    // A header being counted by eye, and how it was before that.
    sealed class Before { public string Device, Zone; public int Leds, ZoneMode, DeviceMode, Touched; }

    // A software effect that is running.
    sealed class Stream { public RgbLook Look; public RgbDevice Device; public int Zone; public double[] Places; public uint[] Last; }

    static readonly object gate = new object();
    static readonly LinkedList<Job> jobs = new LinkedList<Job>();
    static Thread worker;
    static bool working;
    static string error = "";
    static volatile Before counting;
    static int port = 6742;
    static bool again;

    // only the worker touches these
    static RgbLook[] wanted = new RgbLook[0];
    static readonly List<Stream> streams = new List<Stream>();
    static OpenRgbClient live;
    static int livePort, missed;
    static bool showAll;            // everything has to be shown again
    static DateTime nextTry, changedAt, secondTry = DateTime.MaxValue, awake = DateTime.UtcNow;
    static readonly DateTime epoch = DateTime.UtcNow;

    public static bool Busy { get { lock (gate) return working || jobs.Count > 0; } }
    public static string Error { get { lock (gate) return error; } }
    // A header is being counted by eye, so its size isn't the real one now.
    public static bool Counting { get { return counting != null; } }

    // Sets how many LEDs a header has, then shows its look on it, or the board's
    // current effect. color is used when the board is in a mode with a colour per LED.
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

    // How every part should look from now on. Only what changed is sent. Parts
    // that aren't in the list are left alone.
    public static void SetLooks(int sdkPort, RgbLook[] looks)
    {
        Job j = new Job(); j.Looks = looks;
        Add(sdkPort, j);
    }

    // Sends every look once more, for lights that may have lost theirs, as after
    // sleep. Returns at once, and does nothing if there are no looks.
    public static void ShowAgain()
    {
        lock (gate) { again = true; Monitor.Pulse(gate); }
    }

    static void Add(int sdkPort, Job j)
    {
        lock (gate)
        {
            port = sdkPort;
            // only the newest marker position matters, and the newest looks
            Job last = jobs.Last == null ? null : jobs.Last.Value;
            if (last != null && ((j.Marker > 0 && last.Marker > 0) || (j.Looks != null && last.Looks != null))) jobs.RemoveLast();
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
        DateTime due = DateTime.UtcNow;
        while (true)
        {
            Job j = null; int p; bool woke;
            lock (gate)
            {
                if (jobs.Count == 0 && !again)
                {
                    int wait = 1000;
                    if (streams.Count > 0 && live != null) wait = (int)Math.Max(1, Math.Min(FrameMs, (due - DateTime.UtcNow).TotalMilliseconds));
                    Monitor.Wait(gate, wait);
                }
                // the tablet went away in the middle of counting
                if (jobs.Count == 0 && counting != null && unchecked(Environment.TickCount - counting.Touched) > MarkerIdleMs)
                {
                    Job c = new Job(); c.Cancel = true;
                    jobs.AddLast(c);
                }
                if (jobs.Count > 0) { j = jobs.First.Value; jobs.RemoveFirst(); working = true; }
                p = port; woke = again; again = false;
            }
            // the PC slept: the lights may have lost everything since
            DateTime now = DateTime.UtcNow;
            if ((woke || (now - awake).TotalSeconds > 30) && wanted.Length > 0)
            {
                Drop();
                showAll = true; nextTry = now; secondTry = now.AddMilliseconds(SecondTryMs);
            }
            if (j != null) RunJob(j, p);
            else if (wanted.Length > 0 && (streams.Count == 0 || live == null || now >= due))
            {
                due = now.AddMilliseconds(FrameMs);
                KeepUp(p);
            }
            awake = DateTime.UtcNow;
        }
    }

    static void RunJob(Job j, int p)
    {
        string failed = "";
        try
        {
            if (j.Looks != null) TakeLooks(j.Looks, p);
            else
            {
                OpenRgbClient c = Connection(p);
                Work(c, j);
            }
        }
        catch (Exception e)
        {
            failed = e.Message;
            Lost(e);
        }
        // the caller sees the new sizes as soon as Busy ends
        if (j.Cancel) counting = null;
        if (j.Marker == 0 && j.Looks == null) GlassDeckRgb.ScanNow(p);
        if (wanted.Length == 0) Drop();
        lock (gate) { error = failed; working = false; }
    }

    static OpenRgbClient Connection(int p)
    {
        if (live != null && livePort != p) Drop();
        if (live != null) try { live.Pump(); } catch (RgbException) { Drop(); showAll = true; }
        if (live != null) return live;
        OpenRgbClient c = new OpenRgbClient();
        try { c.Connect(p, 3000); } catch { c.Dispose(); throw; }
        live = c; livePort = p; missed = 0;
        return c;
    }

    static void Drop()
    {
        if (live != null) live.Dispose();
        live = null;
        streams.Clear();
    }

    // A refused change leaves the connection usable; anything else doesn't.
    static void Lost(Exception e)
    {
        RgbException r = e as RgbException;
        if (r != null && r.Fault == RgbFault.Other) return;
        Drop();
        showAll = true;
        nextTry = DateTime.UtcNow.AddMilliseconds(RetryMs);
    }

    // ---------------------------------------------------------------- looks
    static void TakeLooks(RgbLook[] looks, int p)
    {
        RgbLook[] old = wanted;
        wanted = looks;
        streams.RemoveAll(delegate(Stream s) { return Array.IndexOf(looks, Same(looks, s.Look)) < 0; });
        if (looks.Length == 0) return;
        bool fresh = live == null;
        OpenRgbClient c;
        try { c = Connection(p); } catch { showAll = true; throw; }
        if (fresh || showAll)
        {
            // still starting: KeepUp shows everything once OpenRGB has settled
            c.Pump();
            if (c.Detecting) { showAll = true; return; }
            showAll = false;
            Show(c, looks);
            return;
        }
        List<RgbLook> changed = new List<RgbLook>();
        foreach (RgbLook l in looks) if (Same(old, l) == null) changed.Add(l);
        Show(c, changed);
    }

    static RgbLook Same(RgbLook[] list, RgbLook look)
    {
        foreach (RgbLook l in list) if (l.SameAs(look)) return l;
        return null;
    }

    // Between jobs: reconnect, catch up after OpenRGB changed, draw.
    static void KeepUp(int p)
    {
        DateTime now = DateTime.UtcNow;
        try
        {
            if (live == null)
            {
                if (now < nextTry) return;
                nextTry = now.AddMilliseconds(RetryMs);
                Connection(p);
                showAll = true; changedAt = now;
                // a fresh look at the sizes too, in case OpenRGB lost them
                GlassDeckRgb.StartScan(p);
            }
            live.Pump();
            if (now >= secondTry) { secondTry = DateTime.MaxValue; showAll = true; }
            if (live.ListChanged) { live.ListChanged = false; showAll = true; changedAt = now; }
            if (showAll && !live.Detecting && (now - changedAt).TotalMilliseconds >= SettleMs)
            {
                showAll = false;
                Show(live, wanted);
            }
            double t = (DateTime.UtcNow - epoch).TotalSeconds;
            foreach (Stream s in streams)
            {
                if (IsCounted(s.Look)) continue;
                uint[] colors = RgbEffects.Draw(s.Look, s.Places, t);
                if (s.Last != null && Equal(colors, s.Last)) continue;
                s.Last = colors;
                missed = live.Frame(s.Device, s.Zone, colors) ? 0 : missed + 1;
                if (missed > MaxMissed) throw new RgbException(RgbFault.Timeout, "OpenRGB stopped answering.");
            }
        }
        catch (Exception e) { Lost(e); }
    }

    static bool Equal(uint[] a, uint[] b)
    {
        if (a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
        return true;
    }

    static bool IsCounted(RgbLook l)
    {
        Before b = counting;
        return b != null && l.Device == b.Device && (l.Zone == "" || l.Zone == b.Zone);
    }

    // One part that fails doesn't keep the others from changing.
    static void Show(OpenRgbClient c, ICollection<RgbLook> looks)
    {
        if (looks.Count == 0) return;
        List<RgbDevice> devices = c.GetDevices();
        string failed = "";
        foreach (RgbLook l in looks)
        {
            streams.RemoveAll(delegate(Stream s) { return s.Look.Device == l.Device && s.Look.Zone == l.Zone; });
            if (IsCounted(l)) continue;     // shown when the counting ends
            foreach (RgbDevice d in devices)
            {
                if (d.Name != l.Device) continue;
                try { ShowOn(c, d, l); }
                catch (RgbException e)
                {
                    if (e.Fault != RgbFault.Other) throw;
                    failed = d.Name + ": " + e.Message;
                }
            }
        }
        if (failed != "") throw new RgbException(RgbFault.Other, failed);
    }

    static void ShowOn(OpenRgbClient c, RgbDevice d, RgbLook l)
    {
        List<RgbZone> zones = RgbEffects.Zones(d, l.Zone);
        if (zones.Count == 0 || Array.IndexOf(RgbEffects.Available(d, l.Zone), l.Effect) < 0) return;
        bool software = RgbEffects.IsSoftware(d, l.Zone, l.Effect, l.Brightness);

        if (l.Zone == "")
        {
            foreach (RgbZone z in zones) if (z.ActiveMode >= 0) c.UpdateZoneMode(d, z, -1);
            ShowPart(c, d, null, d.Modes, zones, l, software);
            return;
        }
        // GIGABYTE's whole-board effects win over everything set per header
        if (d.ActiveMode >= 0 && d.ActiveMode < d.Modes.Count && d.Modes[d.ActiveMode].Has(RgbMode.WholeDevice))
        {
            int calm = RgbEffects.BuiltIn(d.Modes, "static");
            if (calm < 0) calm = RgbEffects.Direct(d.Modes);
            if (calm >= 0) { c.UpdateMode(d, calm); d.ActiveMode = calm; }
        }
        foreach (RgbZone z in zones)
        {
            if (z.Leds == 0) continue;
            List<RgbZone> one = new List<RgbZone>(); one.Add(z);
            ShowPart(c, d, z, z.Modes, one, l, software);
        }
    }

    // z is null for the whole device
    static void ShowPart(OpenRgbClient c, RgbDevice d, RgbZone z, List<RgbMode> modes, List<RgbZone> zones, RgbLook l, bool software)
    {
        int m = software ? -1 : RgbEffects.BuiltIn(modes, l.Effect);
        if (m < 0 && l.Effect == "off") m = RgbEffects.BuiltIn(modes, "static");
        bool fill = m < 0;
        if (m < 0)
        {
            m = RgbEffects.Direct(modes);
            if (m < 0) return;
            RgbMode direct = modes[m].Copy();
            if (direct.Has(RgbMode.HasBrightness)) direct.Brightness = direct.BrightnessMax;
            modes[m] = direct;
        }
        else
        {
            modes[m] = Tuned(modes[m], l);
            fill = modes[m].ColorMode == 1;
        }
        if (z == null) c.UpdateMode(d, m); else c.UpdateZoneMode(d, z, m);

        double[] places = RgbEffects.Places(zones);
        if (places.Length == 0) return;
        if (software)
        {
            Stream s = new Stream();
            s.Look = l; s.Device = d; s.Zone = z == null ? -1 : z.Index; s.Places = places;
            streams.Add(s);
        }
        else if (fill)
        {
            uint[] colors = new uint[places.Length];
            uint color = l.Effect == "off" ? 0 : RgbEffects.Dim(l.Color, l.Brightness / 100.0);
            for (int i = 0; i < colors.Length; i++) colors[i] = color;
            if (z == null) c.UpdateLeds(d, colors); else c.UpdateZoneLeds(d, z.Index, colors);
        }
    }

    // A built-in effect with the look's colour, brightness and speed.
    static RgbMode Tuned(RgbMode mode, RgbLook l)
    {
        RgbMode m = mode.Copy();
        bool colored = l.Effect == "off" || RgbEffects.UsesColor(l.Effect);
        if (m.Has(RgbMode.HasSpeed)) m.Speed = Between(m.SpeedMin, m.SpeedMax, l.Speed);
        // a colour is dimmed itself, which works on every device
        if (m.Has(RgbMode.HasBrightness)) m.Brightness = Between(m.BrightnessMin, m.BrightnessMax, colored ? 100 : l.Brightness);
        if (colored && m.Has(RgbMode.HasOwnColors))
        {
            m.ColorMode = 2;
            m.Colors = new uint[Math.Max(1, Math.Min(64, m.ColorsMin))];
            for (int i = 0; i < m.Colors.Length; i++) m.Colors[i] = l.Effect == "off" ? 0 : RgbEffects.Dim(l.Color, l.Brightness / 100.0);
        }
        else if (colored && m.Has(RgbMode.HasLedColors)) m.ColorMode = 1;
        else if (!colored && m.Has(RgbMode.HasRandom)) m.ColorMode = 3;
        return m;
    }

    // The slow or dark end can be the higher number: GIGABYTE's speed runs from 9 to 0.
    static uint Between(uint min, uint max, int percent)
    {
        return (uint)Math.Round(min + ((double)max - min) * percent / 100);
    }

    // -------------------------------------------------------------- headers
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

    static void StartDirect(OpenRgbClient c, RgbDevice d, RgbZone z)
    {
        int own = RgbEffects.Direct(z.Modes), all = RgbEffects.Direct(d.Modes);
        if (own >= 0) c.UpdateZoneMode(d, z, own);      // the board's other lights keep theirs
        else if (all >= 0) c.UpdateMode(d, all);
        else c.SetCustomMode(d);
    }

    static void EndDirect(OpenRgbClient c, RgbDevice d, RgbZone z, Before was)
    {
        if (RgbEffects.Direct(z.Modes) >= 0) c.UpdateZoneMode(d, z, was.ZoneMode < z.Modes.Count ? was.ZoneMode : -1);
        else if (was.DeviceMode >= 0 && was.DeviceMode < d.Modes.Count) c.UpdateMode(d, was.DeviceMode);
    }

    // A resized header stays dark until the board is told its effect again. The
    // resize also switches the effects of the board's other headers off.
    static void ShowCurrent(OpenRgbClient c, RgbDevice d, RgbZone z, uint color)
    {
        List<RgbLook> here = new List<RgbLook>();
        bool covered = false;
        foreach (RgbLook l in wanted)
            if (l.Device == d.Name) { here.Add(l); covered = covered || l.Zone == "" || l.Zone == z.Name; }
        if (!covered && z.Leds > 0 && d.ActiveMode >= 0 && d.ActiveMode < d.Modes.Count)
        {
            bool own = z.ActiveMode >= 0 && z.ActiveMode < z.Modes.Count;
            c.UpdateMode(d, d.ActiveMode);      // sends every header's own effect too
            if ((own ? z.Modes[z.ActiveMode] : d.Modes[d.ActiveMode]).ColorMode == 1)
            {
                uint[] colors = new uint[z.Leds];
                for (int i = 0; i < colors.Length; i++) colors[i] = color;
                c.UpdateZoneLeds(d, z.Index, colors);
            }
        }
        Show(c, here);
    }
}
