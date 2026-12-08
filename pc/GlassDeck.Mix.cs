// Voice chat sound for the GlassDeck server: mixes the real microphone with
// the soundboard and plays the mix into a virtual cable (VB-CABLE), so friends
// hear both. The soundboard alone also goes to the headset. The headset's
// output is never recorded, so nothing can echo.
//
//   mic --> [Mic line] --+--> mix --> virtual cable (its clock drives the mixer)
//   sounds --------------+
//        \--> [Head line] ----------> headset
//
// Every device runs on its own clock. A GlassDeckLine joins two of them: a
// short buffer that is read a hair faster or slower to keep it half full.
// Compiled at start-up by Add-Type together with GlassDeck.Audio.cs (C# 5).
// Everything above "Windows devices" runs without any sound hardware.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;

// ------------------------------------------------------------- mixing code
// All audio in here is 48 kHz stereo float; a "frame" is one left+right pair.
public class GlassDeckRing
{
    readonly float[] buf;
    readonly int cap;
    int start, count;

    public GlassDeckRing(int frames) { cap = frames; buf = new float[frames * 2]; }

    public int Count { get { lock (buf) return count; } }
    public int Free { get { lock (buf) return cap - count; } }
    public void Clear() { lock (buf) { start = 0; count = 0; } }

    // Writes what fits and says how much that was.
    public int Write(float[] src, int frames)
    {
        lock (buf)
        {
            int n = Math.Min(frames, cap - count);
            int at = (start + count) % cap;
            int first = Math.Min(n, cap - at);
            Array.Copy(src, 0, buf, at * 2, first * 2);
            Array.Copy(src, first * 2, buf, 0, (n - first) * 2);
            count += n;
            return n;
        }
    }

    public int Read(float[] dst, int frames)
    {
        lock (buf)
        {
            int n = Math.Min(frames, count);
            int first = Math.Min(n, cap - start);
            Array.Copy(buf, start * 2, dst, 0, first * 2);
            Array.Copy(buf, 0, dst, first * 2, (n - first) * 2);
            start = (start + n) % cap;
            count -= n;
            return n;
        }
    }

    public void Skip(int frames)
    {
        lock (buf)
        {
            int n = Math.Min(frames, count);
            start = (start + n) % cap;
            count -= n;
        }
    }
}

// Joins two devices whose clocks differ a little (there is always some drift).
public class GlassDeckLine
{
    const double MaxTrim = 0.005;   // at most 0.5 % faster or slower: not audible
    readonly object gate = new object();
    readonly GlassDeckRing ring;
    readonly int baseTarget, maxTarget;
    readonly float[] one = new float[2];
    int target;
    bool primed;
    double frac, level;
    float a0, a1, a2, a3, b0, b1, b2, b3;   // last four frames, left and right
    float lastL, lastR, fade;

    public long Underruns, Overruns;
    public double Trim { get; private set; }

    public GlassDeckLine(int targetFrames)
    {
        baseTarget = target = targetFrames;
        maxTarget = targetFrames * 3;
        ring = new GlassDeckRing(targetFrames * 12);
        Trim = 1;
    }

    public int Fill { get { lock (gate) return ring.Count; } }
    public int Target { get { lock (gate) return target; } }

    // A device went away or came back: forget what was queued.
    public void Reset()
    {
        lock (gate) { ring.Clear(); primed = false; target = baseTarget; Trim = 1; }
    }

    public void Push(float[] src, int frames)
    {
        lock (gate)
        {
            int wrote = ring.Write(src, frames);
            // far too much queued (the reader stalled): jump back to now
            if (wrote < frames || ring.Count > target * 6)
            {
                ring.Skip(ring.Count - target);
                level = target;
                Overruns++;
            }
        }
    }

    // Always fills dst: with silence until there is enough to play.
    public void Pull(float[] dst, int frames)
    {
        lock (gate)
        {
            int i = 0;
            if (!primed && ring.Count >= Math.Max(target, frames + 4))
            {
                primed = true;
                level = ring.Count;
                frac = 1; fade = 0;
                a0 = a1 = a2 = a3 = b0 = b1 = b2 = b3 = 0;
            }
            if (primed)
            {
                level += (ring.Count - level) * 0.05;
                double trim = (level - target) / target * 0.01;
                Trim = 1 + Math.Max(-MaxTrim, Math.Min(MaxTrim, trim));
                for (; i < frames; i++)
                {
                    while (frac >= 1)
                    {
                        if (ring.Read(one, 1) == 0) { primed = false; break; }
                        a0 = a1; a1 = a2; a2 = a3; a3 = one[0];
                        b0 = b1; b1 = b2; b2 = b3; b3 = one[1];
                        frac -= 1;
                    }
                    if (!primed)
                    {
                        // ran dry: wait for a slightly longer queue next time
                        Underruns++;
                        target = Math.Min(maxTarget, target + 240);
                        break;
                    }
                    float t = (float)frac;
                    if (fade < 1) fade = Math.Min(1, fade + 1f / 240);
                    lastL = Cubic(a0, a1, a2, a3, t) * fade;
                    lastR = Cubic(b0, b1, b2, b3, t) * fade;
                    dst[i * 2] = lastL;
                    dst[i * 2 + 1] = lastR;
                    frac += Trim;
                }
            }
            // no data: let the last sample die away instead of clicking
            for (; i < frames; i++)
            {
                lastL *= 0.97f; lastR *= 0.97f;
                if (Math.Abs(lastL) < 1e-5f) lastL = 0;
                if (Math.Abs(lastR) < 1e-5f) lastR = 0;
                dst[i * 2] = lastL;
                dst[i * 2 + 1] = lastR;
            }
        }
    }

    static float Cubic(float p0, float p1, float p2, float p3, float t)
    {
        return p1 + 0.5f * t * (p2 - p0 + t * (2 * p0 - 5 * p1 + 4 * p2 - p3 + t * (3 * (p1 - p2) + p3 - p0)));
    }
}

// Where a pad's audio comes from: 48 kHz stereo float, read in order.
public interface IGlassDeckSource : IDisposable
{
    int Read(float[] dst, int frames);   // 0 at the end
    long LengthMs { get; }
}

public delegate IGlassDeckSource GlassDeckOpen();

// One playing pad. A thread of its own decodes a second ahead.
public class GlassDeckVoice
{
    public readonly string Key;
    readonly GlassDeckOpen open;
    readonly GlassDeckRing ring = new GlassDeckRing(48000);
    readonly ManualResetEvent opened = new ManualResetEvent(false);
    readonly AutoResetEvent wake = new AutoResetEvent(false);
    readonly Thread thread;
    float[] tmp = new float[960];
    volatile float gain;
    volatile bool paused, stopping, ended, done;
    volatile string error;
    float now;          // the gain in use, moves smoothly to the wanted one
    long played;
    long lengthMs;

    public GlassDeckVoice(string key, GlassDeckOpen open, float gain)
    {
        Key = key;
        this.open = open;
        this.gain = now = gain;
        thread = new Thread(Decode);
        thread.IsBackground = true;
        thread.Name = "GlassDeck sound";
        thread.SetApartmentState(ApartmentState.MTA);
        thread.Start();
    }

    public float Gain { get { return gain; } set { gain = value; } }
    public bool Paused { get { return paused; } set { paused = value; } }
    public bool Done { get { return done; } }
    public string Error { get { return error; } }
    public long LengthMs { get { return Interlocked.Read(ref lengthMs); } }
    public long PositionMs { get { return Interlocked.Read(ref played) / 48; } }

    // Waits until the file is open and its first audio is there.
    public bool WaitOpen(int ms) { return opened.WaitOne(ms) && error == null; }

    // Fades out within one block. The file is closed when this returns true,
    // so it can be deleted.
    public bool Stop(int waitMs)
    {
        stopping = true;
        wake.Set();
        return thread.Join(waitMs);
    }

    void Decode()
    {
        IGlassDeckSource src = null;
        try
        {
            src = open();
            Interlocked.Exchange(ref lengthMs, src.LengthMs);
            float[] buf = new float[4096 * 2];
            while (!stopping)
            {
                if (ring.Free < 4096) { opened.Set(); wake.WaitOne(50); continue; }
                int n = src.Read(buf, 4096);
                if (n <= 0) break;
                ring.Write(buf, n);
                opened.Set();
            }
        }
        catch (Exception e) { error = e.Message; }
        finally
        {
            if (src != null) { try { src.Dispose(); } catch { } }
            ended = true;
            opened.Set();
        }
    }

    // Adds this sound to acc. Called by the mixer only.
    public void MixInto(float[] acc, int frames)
    {
        if (done) return;
        float want = paused || stopping ? 0 : gain;
        if (now == 0 && want == 0)
        {
            if (stopping) done = true;
            if (paused || stopping) return;
        }
        if (tmp.Length < frames * 2) tmp = new float[frames * 2];
        bool wasEnded = ended;          // read before the ring: no more is coming
        int n = ring.Read(tmp, frames);
        float step = (want - now) / frames;
        for (int i = 0; i < n; i++)
        {
            now += step;
            acc[i * 2] += tmp[i * 2] * now;
            acc[i * 2 + 1] += tmp[i * 2 + 1] * now;
        }
        now = want;
        Interlocked.Add(ref played, n);
        if (n > 0) wake.Set();
        if (n < frames && wasEnded) done = true;
    }
}

// Keeps a sum of loud sounds below full scale without hard clipping.
public class GlassDeckLimiter
{
    const float Ceiling = 0.97f;
    float env;

    public void Run(float[] x, int frames)
    {
        for (int i = 0; i < frames; i++)
        {
            float p = Math.Max(Math.Abs(x[i * 2]), Math.Abs(x[i * 2 + 1]));
            env = Math.Max(p, env * 0.9998f);       // back to normal in about 0.1 s
            if (env > Ceiling)
            {
                float g = Ceiling / env;
                x[i * 2] *= g;
                x[i * 2 + 1] *= g;
            }
        }
    }
}

public class GlassDeckMixCore
{
    const int Block = 480;
    public readonly GlassDeckLine Mic = new GlassDeckLine(1200);    // 25 ms
    public readonly GlassDeckLine Head = new GlassDeckLine(1440);   // 30 ms
    readonly List<GlassDeckVoice> voices = new List<GlassDeckVoice>();
    readonly GlassDeckLimiter limitCable = new GlassDeckLimiter(), limitHead = new GlassDeckLimiter();
    readonly float[] mic = new float[Block * 2], snd = new float[Block * 2], head = new float[Block * 2], cable = new float[Block * 2];
    volatile float micLevel = 1, friendsLevel = 0.8f, headLevel = 0.8f;
    float micNow = 1, friendsNow = 0.8f, headNow = 0.8f;
    volatile float micPeak, cablePeak, micRaw;

    public float MicLevel { get { return micLevel; } set { micLevel = value; } }
    public float FriendsLevel { get { return friendsLevel; } set { friendsLevel = value; } }
    public float HeadLevel { get { return headLevel; } set { headLevel = value; } }
    public float MicPeak { get { return micPeak; } }
    public float CablePeak { get { return cablePeak; } }
    public float MicRaw { get { return micRaw; } }       // before the mic level

    public void Add(GlassDeckVoice v) { lock (voices) voices.Add(v); }

    public GlassDeckVoice Find(string key)
    {
        lock (voices) return voices.Find(delegate (GlassDeckVoice v) { return !v.Done && v.Key == key; });
    }

    public List<GlassDeckVoice> Voices()
    {
        lock (voices) return voices.FindAll(delegate (GlassDeckVoice v) { return !v.Done; });
    }

    // Forgets a sound at once, without waiting for the mixer to fade it.
    public void Remove(GlassDeckVoice v) { lock (voices) voices.Remove(v); }

    // Makes the next frames for the cable and queues the same stretch of the
    // soundboard for the headset.
    public void Render(float[] dst, int frames)
    {
        int at = 0;
        while (at < frames)
        {
            int n = Math.Min(Block, frames - at);
            Array.Clear(snd, 0, snd.Length);
            lock (voices)
            {
                for (int i = voices.Count - 1; i >= 0; i--)
                {
                    voices[i].MixInto(snd, n);
                    if (voices[i].Done) voices.RemoveAt(i);
                }
            }
            Mic.Pull(mic, n);
            float m = micLevel, f = friendsLevel, h = headLevel;
            float dm = (m - micNow) / n, df = (f - friendsNow) / n, dh = (h - headNow) / n;
            float mp = 0, cp = 0, raw = 0;
            for (int i = 0; i < n * 2; i++)
            {
                if ((i & 1) == 0) { micNow += dm; friendsNow += df; headNow += dh; }
                float v = mic[i] * micNow;
                mp = Math.Max(mp, Math.Abs(v));
                raw = Math.Max(raw, Math.Abs(mic[i]));
                cable[i] = v + snd[i] * friendsNow;
                head[i] = snd[i] * headNow;
            }
            micNow = m; friendsNow = f; headNow = h;
            limitCable.Run(cable, n);
            limitHead.Run(head, n);
            for (int i = 0; i < n * 2; i++) cp = Math.Max(cp, Math.Abs(cable[i]));
            micPeak = Math.Max(mp, micPeak * 0.97f);
            cablePeak = Math.Max(cp, cablePeak * 0.97f);
            micRaw = Math.Max(raw, micRaw * 0.97f);
            Head.Push(head, n);
            Array.Copy(cable, 0, dst, at * 2, n * 2);
            at += n;
        }
    }
}

// Which device to use for what. No Windows calls in here.
public static class GlassDeckMixPick
{
    static readonly Regex Virtual = new Regex(@"VB-Audio|\bCABLE\b|Voicemeeter|Virtual (Audio )?Cable", RegexOptions.IgnoreCase);

    public static bool IsVirtual(string name) { return name != null && Virtual.IsMatch(name); }

    // The one install.sound.ps1 adds; VoiceMeeter's devices are not this.
    public static bool IsCable(string name) { return name != null && name.IndexOf("VB-Audio Virtual Cable", StringComparison.OrdinalIgnoreCase) >= 0; }

    public static bool IsVoicemeeter(string name) { return name != null && name.IndexOf("Voicemeeter", StringComparison.OrdinalIgnoreCase) >= 0; }

    static GlassDeckAudioDevice Default(IList<GlassDeckAudioDevice> list)
    {
        foreach (GlassDeckAudioDevice d in list) if (d.IsDefault) return d;
        return null;
    }

    // "Same as Windows" while Windows uses a virtual device: Real() took the
    // first real one, and with several of those that is only a guess. The name
    // of the virtual one, or null when nothing was guessed.
    public static string Guessed(IList<GlassDeckAudioDevice> list, string chosenId)
    {
        GlassDeckAudioDevice d = Default(list);
        if (!string.IsNullOrEmpty(chosenId) || d == null || !IsVirtual(d.Name)) return null;
        int real = 0;
        foreach (GlassDeckAudioDevice x in list) if (!IsVirtual(x.Name)) real++;
        return real > 1 ? d.Name : null;
    }

    // What is wrong with the speaker Windows itself uses, or null.
    public static string Speaker(IList<GlassDeckAudioDevice> outputs, bool voicemeeterRuns)
    {
        GlassDeckAudioDevice d = Default(outputs);
        if (d == null) return null;
        if (IsCable(d.Name)) return "Windows plays everything into " + d.Name + ", so friends hear your whole PC and you don't. On the PC, pick your headset in Settings, System, Sound.";
        if (IsVoicemeeter(d.Name) && !voicemeeterRuns) return "Windows plays everything into VoiceMeeter, which is closed, so you hear no games or friends. On the PC, pick your headset in Settings, System, Sound.";
        return null;
    }

    static GlassDeckAudioDevice Saved(IList<GlassDeckAudioDevice> list, string id, string name)
    {
        foreach (GlassDeckAudioDevice d in list) if (d.Id == id) return d;
        // another USB port gives the same headset a new id
        if (!string.IsNullOrEmpty(name)) foreach (GlassDeckAudioDevice d in list) if (d.Name == name) return d;
        return null;
    }

    // The cable's playback side. Only a virtual device will do: anything else
    // would play the microphone out loud.
    public static GlassDeckAudioDevice Cable(IList<GlassDeckAudioDevice> outputs, string id, string name)
    {
        if (!string.IsNullOrEmpty(id))
        {
            GlassDeckAudioDevice d = Saved(outputs, id, name);
            if (d != null && IsVirtual(d.Name)) return d;
        }
        foreach (GlassDeckAudioDevice d in outputs) if (d.Name.StartsWith("CABLE Input", StringComparison.OrdinalIgnoreCase)) return d;
        foreach (GlassDeckAudioDevice d in outputs) if (d.Name.IndexOf("VB-Audio Virtual Cable", StringComparison.OrdinalIgnoreCase) >= 0) return d;
        return null;
    }

    // Installing a cable can make it the default device. The id to go back
    // to, or null when the default is fine or the old device isn't there.
    public static string Undo(IList<GlassDeckAudioDevice> list, string nowId, string beforeId, string beforeName)
    {
        foreach (GlassDeckAudioDevice d in list)
        {
            if (d.Id != nowId || !IsCable(d.Name)) continue;
            GlassDeckAudioDevice b = Saved(list, beforeId, beforeName);
            return b == null || IsCable(b.Name) ? null : b.Id;
        }
        return null;
    }

    // Where the cable comes out: what friends' apps record from.
    public static GlassDeckAudioDevice OtherEnd(IList<GlassDeckAudioDevice> inputs, string cable)
    {
        int at = cable == null ? -1 : cable.IndexOf('(');
        if (at < 0) return null;
        foreach (GlassDeckAudioDevice d in inputs) if (IsVirtual(d.Name) && d.Name.EndsWith(cable.Substring(at), StringComparison.OrdinalIgnoreCase)) return d;
        return null;
    }

    // The real mic or headset. With nothing chosen it follows Windows, but
    // never to a virtual device: the cable feeding itself would howl.
    // A chosen one that is unplugged gives null: wait for it.
    public static GlassDeckAudioDevice Real(IList<GlassDeckAudioDevice> list, string id, string name)
    {
        if (!string.IsNullOrEmpty(id))
        {
            GlassDeckAudioDevice d = Saved(list, id, name);
            return d != null && !IsVirtual(d.Name) ? d : null;
        }
        foreach (GlassDeckAudioDevice d in list) if (d.IsDefault && !IsVirtual(d.Name)) return d;
        foreach (GlassDeckAudioDevice d in list) if (!IsVirtual(d.Name)) return d;
        return null;
    }
}

// A device that another app keeps for itself. VoiceMeeter does that with the
// headset on its A1 button, and with a mic only when told to.
public static class GlassDeckBusy
{
    public const string Other = "Another app is using it on its own";
    public const string Voicemeeter = "VoiceMeeter is using it on its own";

    static readonly Regex App = new Regex(@"^voicemeeter(pro|8)?(_?x64)?$", RegexOptions.IgnoreCase);

    public static bool IsVoicemeeter(string process) { return App.IsMatch(process); }

    public static bool VoicemeeterRuns()
    {
        bool found = false;
        foreach (System.Diagnostics.Process p in System.Diagnostics.Process.GetProcesses())
        {
            try { if (IsVoicemeeter(p.ProcessName)) found = true; } catch { }
            p.Dispose();
        }
        return found;
    }

    // What a refusal to open means, or null when it isn't about sharing.
    // 0x8889000A: in use. 0x8889000F and 0x800700AA: what some drivers say
    // instead, so those only count when VoiceMeeter is there to blame.
    public static string Why(int hr, bool voicemeeterRuns)
    {
        bool sure = hr == unchecked((int)0x8889000A);
        if (!sure && hr != unchecked((int)0x8889000F) && hr != unchecked((int)0x800700AA)) return null;
        return voicemeeterRuns ? Voicemeeter : sure ? Other : null;
    }
}

// --------------------------------------------------------- Windows devices
// Decodes MP3, WAV, M4A and WMA with Media Foundation, which also converts
// to 48 kHz stereo float.
public class GlassDeckFileSource : IGlassDeckSource
{
    const int FirstAudio = unchecked((int)0xFFFFFFFD), AllStreams = unchecked((int)0xFFFFFFFE), MediaSource = -1;

    [StructLayout(LayoutKind.Sequential)]
    struct PROPVARIANT { public ushort vt, r1, r2, r3; public long value; public IntPtr more; }

    [ComImport, Guid("44ae0fa8-ea31-4109-8d2e-4cae4997c555"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFMediaType
    {
        void a0(); void a1(); void a2(); void a3(); void a4(); void a5(); void a6(); void a7(); void a8();
        void a9(); void a10(); void a11(); void a12(); void a13(); void a14(); void a15(); void a16(); void a17();
        [PreserveSig] int SetUINT32(ref Guid key, int value);
        void a19(); void a20();
        [PreserveSig] int SetGUID(ref Guid key, ref Guid value);
    }

    [ComImport, Guid("c40a00f2-b93a-4d80-ae8c-5a1c634f58e4"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFSample
    {
        void a0(); void a1(); void a2(); void a3(); void a4(); void a5(); void a6(); void a7(); void a8(); void a9();
        void a10(); void a11(); void a12(); void a13(); void a14(); void a15(); void a16(); void a17(); void a18(); void a19();
        void a20(); void a21(); void a22(); void a23(); void a24(); void a25(); void a26(); void a27(); void a28(); void a29();
        void s0(); void s1(); void s2(); void s3(); void s4(); void s5(); void s6(); void s7();
        [PreserveSig] int ConvertToContiguousBuffer(out IMFMediaBuffer buffer);
    }

    [ComImport, Guid("045FA593-8799-42b8-BC8D-8968C6453507"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFMediaBuffer
    {
        [PreserveSig] int Lock(out IntPtr data, out int max, out int length);
        [PreserveSig] int Unlock();
    }

    [ComImport, Guid("70ae66f2-c809-4e4f-8915-bdcb406b7993"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMFSourceReader
    {
        void GetStreamSelection();
        [PreserveSig] int SetStreamSelection(int stream, [MarshalAs(UnmanagedType.Bool)] bool on);
        void GetNativeMediaType();
        void GetCurrentMediaType();
        [PreserveSig] int SetCurrentMediaType(int stream, IntPtr reserved, IMFMediaType type);
        void SetCurrentPosition();
        [PreserveSig] int ReadSample(int stream, int control, out int actual, out int flags, out long time, out IMFSample sample);
        void Flush();
        void GetServiceForStream();
        [PreserveSig] int GetPresentationAttribute(int stream, ref Guid key, out PROPVARIANT value);
    }

    [DllImport("mfplat.dll")] static extern int MFStartup(int version, int flags);
    [DllImport("mfplat.dll")] static extern int MFCreateMediaType(out IMFMediaType type);
    [DllImport("mfreadwrite.dll", CharSet = CharSet.Unicode)] static extern int MFCreateSourceReaderFromURL(string url, IntPtr attributes, out IMFSourceReader reader);

    static readonly object startGate = new object();
    static bool started;
    IMFSourceReader reader;
    float[] left = new float[0];
    int leftAt, leftCount;      // in floats
    bool end;

    public long LengthMs { get; private set; }

    static void Check(int hr, string what)
    {
        if (hr >= 0) return;
        if (hr == unchecked((int)0xC00D36C4)) throw new InvalidOperationException("Windows can't read this kind of sound file.");
        throw new InvalidOperationException(what + " (0x" + hr.ToString("X8") + ")");
    }

    static void Set(IMFMediaType t, string key, int value) { Guid k = new Guid(key); Check(t.SetUINT32(ref k, value), "Sound format"); }
    static void Set(IMFMediaType t, string key, string value) { Guid k = new Guid(key), v = new Guid(value); Check(t.SetGUID(ref k, ref v), "Sound format"); }

    public GlassDeckFileSource(string path)
    {
        try
        {
            lock (startGate)
            {
                if (!started) { Check(MFStartup(0x00020070, 0), "Windows Media Foundation didn't start"); started = true; }
            }
            Check(MFCreateSourceReaderFromURL(path, IntPtr.Zero, out reader), "Couldn't open the file");
        }
        catch (DllNotFoundException) { throw new InvalidOperationException("This Windows has no Media Foundation, so it can't decode sounds."); }
        try
        {
            Check(reader.SetStreamSelection(AllStreams, false), "Couldn't read the file");
            Check(reader.SetStreamSelection(FirstAudio, true), "There is no sound in this file");
            IMFMediaType t;
            Check(MFCreateMediaType(out t), "Sound format");
            Set(t, "48eba18e-f8c9-4687-bf11-0a74c9f96a8f", "73647561-0000-0010-8000-00AA00389B71"); // audio
            Set(t, "f7e34c9a-42e8-4714-b74b-cb29d72c35e5", "00000003-0000-0010-8000-00AA00389B71"); // float
            Set(t, "37e48bf5-645e-4c5b-89de-ada9e29b696a", 2);          // channels
            Set(t, "5faeeae7-0290-4c31-9e8a-c534f68d9dba", 48000);      // rate
            Set(t, "f2deb57f-40fa-4764-aa33-ed4f2d1ff669", 32);         // bits
            Set(t, "322de230-9eeb-43bd-ab7a-ff412251541d", 8);          // bytes per frame
            Set(t, "1aab75c8-cfef-451c-ab95-ac034b8e1731", 384000);     // bytes per second
            int hr = reader.SetCurrentMediaType(FirstAudio, IntPtr.Zero, t);
            Marshal.ReleaseComObject(t);
            Check(hr, "Windows can't decode this sound");
            Guid duration = new Guid("6c990d33-bb8e-477a-8598-0d5d96fcd88a");
            PROPVARIANT v;
            if (reader.GetPresentationAttribute(MediaSource, ref duration, out v) >= 0 && v.vt == 21) LengthMs = v.value / 10000;
        }
        catch { Dispose(); throw; }
    }

    public int Read(float[] dst, int frames)
    {
        int want = frames * 2, got = 0;
        while (got < want)
        {
            if (leftCount == 0 && !Next()) break;
            int n = Math.Min(want - got, leftCount);
            Array.Copy(left, leftAt, dst, got, n);
            leftAt += n; leftCount -= n; got += n;
        }
        return got / 2;
    }

    bool Next()
    {
        while (!end)
        {
            int actual, flags; long time; IMFSample sample;
            Check(reader.ReadSample(FirstAudio, 0, out actual, out flags, out time, out sample), "Couldn't decode the sound");
            if ((flags & 1) != 0) throw new InvalidOperationException("Couldn't decode the sound.");
            if ((flags & 2) != 0) end = true;
            if (sample == null) continue;
            IMFMediaBuffer b = null;
            try
            {
                Check(sample.ConvertToContiguousBuffer(out b), "Couldn't decode the sound");
                IntPtr p; int max, len;
                Check(b.Lock(out p, out max, out len), "Couldn't decode the sound");
                int n = len / 8 * 2;
                if (left.Length < n) left = new float[n];
                Marshal.Copy(p, left, 0, n);
                b.Unlock();
                leftAt = 0; leftCount = n;
            }
            finally
            {
                if (b != null) Marshal.ReleaseComObject(b);
                Marshal.ReleaseComObject(sample);
            }
            if (leftCount > 0) return true;
        }
        return false;
    }

    public void Dispose()
    {
        if (reader != null) { Marshal.ReleaseComObject(reader); reader = null; }
    }
}

// One device: opens it, keeps it running, and opens it again after it was
// unplugged, changed format or was swapped for another one.
public class GlassDeckEndpoint
{
    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    struct WAVEFORMATEX { public ushort tag, channels; public int rate, bytesPerSecond; public ushort blockAlign, bits, extra; }

    [ComImport, Guid("1CB9AD4C-DBFA-4c32-B178-C2F568A703B2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IAudioClient
    {
        [PreserveSig] int Initialize(int shareMode, uint flags, long duration, long period, IntPtr format, IntPtr session);
        [PreserveSig] int GetBufferSize(out int frames);
        [PreserveSig] int GetStreamLatency(out long latency);
        [PreserveSig] int GetCurrentPadding(out int frames);
        [PreserveSig] int IsFormatSupported(int shareMode, IntPtr format, IntPtr closest);
        [PreserveSig] int GetMixFormat(out IntPtr format);
        [PreserveSig] int GetDevicePeriod(out long normal, out long min);
        [PreserveSig] int Start();
        [PreserveSig] int Stop();
        [PreserveSig] int Reset();
        [PreserveSig] int SetEventHandle(IntPtr handle);
        [PreserveSig] int GetService(ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object service);
    }

    [ComImport, Guid("F294ACFC-3146-4483-A7BF-ADDCA7C260E2"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioRenderClient
    {
        [PreserveSig] int GetBuffer(int frames, out IntPtr data);
        [PreserveSig] int ReleaseBuffer(int frames, int flags);
    }

    [ComImport, Guid("C8ADBD64-E71E-48a0-A4DE-185C395CD317"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioCaptureClient
    {
        [PreserveSig] int GetBuffer(out IntPtr data, out int frames, out int flags, IntPtr devicePosition, IntPtr qpcPosition);
        [PreserveSig] int ReleaseBuffer(int frames);
        [PreserveSig] int GetNextPacketSize(out int frames);
    }

    [DllImport("avrt.dll", CharSet = CharSet.Unicode)] static extern IntPtr AvSetMmThreadCharacteristics(string task, ref int index);
    [DllImport("avrt.dll")] static extern bool AvRevertMmThreadCharacteristics(IntPtr handle);

    class DeviceGone : Exception { public DeviceGone(string m) : base(m) { } }

    public delegate void Audio(float[] buffer, int frames);

    readonly bool capture;
    readonly Audio audio;
    readonly Action reset;
    readonly AutoResetEvent kick = new AutoResetEvent(false);
    readonly Thread thread;
    volatile string wanted, state = "missing";
    volatile bool quit;

    // "missing" (not plugged in), "opening", "ok", "blocked" (privacy
    // settings) or a sentence about what Windows said.
    public string State { get { return state; } }
    public bool Running { get { return state == "ok"; } }

    public GlassDeckEndpoint(string name, bool capture, Audio audio, Action reset)
    {
        this.capture = capture;
        this.audio = audio;
        this.reset = reset;
        thread = new Thread(Run);
        thread.IsBackground = true;
        thread.Name = "GlassDeck " + name;
        thread.SetApartmentState(ApartmentState.MTA);
        thread.Start();
    }

    // null: no device right now
    public void Want(string id)
    {
        if (id == wanted) return;
        wanted = id;
        kick.Set();
    }

    public void Quit() { quit = true; kick.Set(); }
    public bool Join(int ms) { return thread.Join(ms); }

    void Run()
    {
        int index = 0;
        IntPtr mm = IntPtr.Zero;
        try { mm = AvSetMmThreadCharacteristics("Pro Audio", ref index); } catch { }
        string last = null;
        while (!quit)
        {
            string id = wanted;
            if (id == null) { state = "missing"; last = null; kick.WaitOne(1000); continue; }
            if (id != last) state = "opening";      // a retry keeps showing what is wrong
            last = id;
            try { Stream(id); }
            catch (UnauthorizedAccessException) { state = "blocked"; }
            catch (Exception e) { state = e.Message.Contains("80070005") ? "blocked" : e.Message; }
            try { reset(); } catch { }
            if (!quit && id == wanted) kick.WaitOne(1000);
        }
        state = "missing";
        if (mm != IntPtr.Zero) AvRevertMmThreadCharacteristics(mm);
    }

    static void Check(int hr, string what)
    {
        if (hr >= 0) return;
        if (hr == unchecked((int)0x80070005)) throw new UnauthorizedAccessException();
        if (hr == unchecked((int)0x88890004)) throw new DeviceGone("The device was unplugged.");
        string busy = GlassDeckBusy.Why(hr, GlassDeckBusy.VoicemeeterRuns());
        if (busy != null) throw new DeviceGone(busy);
        throw new DeviceGone(what + " (0x" + hr.ToString("X8") + ")");
    }

    void Stream(string id)
    {
        IAudioClient client = null;
        object service = null;
        IntPtr format = Marshal.AllocHGlobal(18);
        using (AutoResetEvent ready = new AutoResetEvent(false))
        {
            try
            {
                client = GlassDeckAudio.Open<IAudioClient>(id);
                WAVEFORMATEX f = new WAVEFORMATEX();
                f.tag = 3; f.channels = 2; f.rate = 48000; f.bits = 32; f.blockAlign = 8; f.bytesPerSecond = 384000;
                Marshal.StructureToPtr(f, format, false);
                // shared, event-driven; Windows converts from the device's own format
                Check(client.Initialize(0, 0x00040000u | 0x80000000u | 0x08000000u, 200000, 0, format, IntPtr.Zero), "Couldn't open the device");
                Check(client.SetEventHandle(ready.SafeWaitHandle.DangerousGetHandle()), "Couldn't start the device");
                int size;
                Check(client.GetBufferSize(out size), "Couldn't start the device");
                Guid iid = capture ? typeof(IAudioCaptureClient).GUID : typeof(IAudioRenderClient).GUID;
                Check(client.GetService(ref iid, out service), "Couldn't start the device");
                float[] buf = new float[size * 2];
                reset();
                if (!capture) Silence((IAudioRenderClient)service, size);
                Check(client.Start(), "Couldn't start the device");
                int quiet = 0;
                while (!quit && wanted == id)
                {
                    if (!ready.WaitOne(250))
                    {
                        // a dead device can simply stop asking
                        if (++quiet >= 8) throw new DeviceGone("The device stopped answering.");
                        int pad;
                        Check(client.GetCurrentPadding(out pad), "The device stopped");
                        continue;
                    }
                    quiet = 0;
                    if (capture) buf = Capture((IAudioCaptureClient)service, buf);
                    else Play(client, (IAudioRenderClient)service, buf, size);
                    if (state != "ok") state = "ok";
                }
            }
            finally
            {
                if (client != null) { try { client.Stop(); } catch { } }
                if (service != null) Marshal.ReleaseComObject(service);
                if (client != null) Marshal.ReleaseComObject(client);
                Marshal.FreeHGlobal(format);
            }
        }
    }

    static void Silence(IAudioRenderClient render, int frames)
    {
        IntPtr p;
        Check(render.GetBuffer(frames, out p), "Couldn't start the device");
        Check(render.ReleaseBuffer(frames, 2), "Couldn't start the device");
    }

    void Play(IAudioClient client, IAudioRenderClient render, float[] buf, int size)
    {
        int pad;
        Check(client.GetCurrentPadding(out pad), "The device stopped");
        int n = size - pad;
        if (n <= 0) return;
        audio(buf, n);
        IntPtr p;
        Check(render.GetBuffer(n, out p), "The device stopped");
        Marshal.Copy(buf, 0, p, n * 2);
        Check(render.ReleaseBuffer(n, 0), "The device stopped");
    }

    float[] Capture(IAudioCaptureClient cap, float[] buf)
    {
        int next;
        Check(cap.GetNextPacketSize(out next), "The device stopped");
        while (next > 0)
        {
            IntPtr p; int n, flags;
            Check(cap.GetBuffer(out p, out n, out flags, IntPtr.Zero, IntPtr.Zero), "The device stopped");
            if (buf.Length < n * 2) buf = new float[n * 2];
            if ((flags & 2) != 0) Array.Clear(buf, 0, n * 2); else Marshal.Copy(p, buf, 0, n * 2);
            Check(cap.ReleaseBuffer(n), "The device stopped");
            audio(buf, n);
            Check(cap.GetNextPacketSize(out next), "The device stopped");
        }
        return buf;
    }
}

public class GlassDeckMixStatus
{
    public bool On, Ready;                      // Ready: pads go through the mixer
    public string CableId, CableName, CableState;
    public string MicId, MicName, MicState;
    public string HeadId, HeadName, HeadState;
    public float MicPeak, FriendsPeak;          // 0..1
    public long MicGaps, HeadGaps;              // times a device's queue ran dry
}

// "PC audio": one level for every app except GlassDeck, so the soundboard
// stays as loud as it was. It turns down each app's own volume in Windows, and
// Windows remembers those volumes. So the level an app had is written to disk
// before it is touched, and put back when voice chat is turned off, when
// GlassDeck stops, or at the next start after a crash. An app that is closed
// at that moment gets its level back when it next plays something.
public interface IGlassDeckApps
{
    Dictionary<string, float> Read();           // app -> volume in Windows now
    void Write(string app, float volume);
}

public class GlassDeckPcLevel
{
    class Entry
    {
        public float Own, Scale, Before;        // Before: the scale until the last change
        public bool FromDisk;                   // we don't know yet if that change got done
    }

    const float Least = 0.01f;
    readonly object gate = new object();
    readonly AutoResetEvent wake = new AutoResetEvent(false);
    readonly Dictionary<string, Entry> known = new Dictionary<string, Entry>();
    readonly IGlassDeckApps apps;
    readonly string file;
    float level = 1;
    bool quit;
    Thread thread;

    public GlassDeckPcLevel(IGlassDeckApps apps, string file)
    {
        this.apps = apps;
        this.file = file;
        Load();
    }

    static bool Near(float a, float b) { return Math.Abs(a - b) < 0.004f; }

    // 1 puts every app back.
    public void Set(float to)
    {
        lock (gate) level = Math.Max(Least, Math.Min(1, to));
        wake.Set();
    }

    public void Start()
    {
        thread = new Thread(Run);
        thread.IsBackground = true;
        thread.Name = "GlassDeck PC audio";
        thread.SetApartmentState(ApartmentState.MTA);
        thread.Start();
    }

    // Puts everything back before it returns.
    public void Stop()
    {
        lock (gate) { level = 1; quit = true; }
        wake.Set();
        if (thread != null) thread.Join(3000);
    }

    void Run()
    {
        while (true)
        {
            bool last;
            lock (gate) last = quit;
            try { Tick(); } catch { }           // no output device right now: try again
            if (last) return;
            wake.WaitOne(2000);                 // apps that start later
        }
    }

    // The app's own level: what its slider shows and sets.
    public float Own(string app, float inWindows)
    {
        lock (gate)
        {
            Entry e;
            if (!known.TryGetValue(app, out e)) return inWindows;
            if (Settle(e, inWindows)) Save();
            return e.Own;
        }
    }

    public void SetOwn(string app, float own)
    {
        lock (gate)
        {
            own = Math.Max(0, Math.Min(1, own));
            Entry e;
            if (!known.TryGetValue(app, out e)) { apps.Write(app, own); return; }
            e.Own = own;
            e.FromDisk = false;
            Save();
            apps.Write(app, own * e.Scale);
        }
    }

    // Compares what we believe with what Windows says.
    // True when the note on disk is out of date now.
    static bool Settle(Entry e, float v)
    {
        if (Near(v, e.Own * e.Scale)) { e.FromDisk = false; return false; }
        if (e.FromDisk)
        {
            // GlassDeck died between writing the plan and doing it
            e.FromDisk = false;
            if (Near(v, e.Own * e.Before)) { e.Scale = e.Before; return false; }
            // moved while GlassDeck wasn't there to turn it down, maybe long
            // ago with an older version: what it is now is what they want
            e.Own = v;
            e.Scale = e.Before = 1;
            return true;
        }
        // somebody moved it in Windows: that is the app's own level now
        e.Own = Math.Min(1, v / e.Scale);
        return true;
    }

    public void Tick()
    {
        lock (gate)
        {
            if (level == 1 && known.Count == 0) return;
            List<string> change = new List<string>(), back = new List<string>();
            bool stale = false;
            foreach (KeyValuePair<string, float> a in apps.Read())
            {
                Entry e;
                if (known.TryGetValue(a.Key, out e)) stale |= Settle(e, a.Value);
                else if (level == 1) continue;
                else known[a.Key] = e = new Entry { Own = a.Value, Scale = 1, Before = 1 };
                if (e.Scale == level)
                {
                    // already at its own level: an old note could only mislead
                    if (level == 1) { known.Remove(a.Key); stale = true; }
                    continue;
                }
                e.Before = e.Scale;
                e.Scale = level;
                change.Add(a.Key);
                if (level == 1) back.Add(a.Key);
            }
            if (change.Count == 0) { if (stale) Save(); return; }
            Save();                             // first the note, then the volume
            foreach (string k in change)
            {
                try { apps.Write(k, known[k].Own * known[k].Scale); }
                catch { known[k].Scale = known[k].Before; back.Remove(k); }     // gone: next time
            }
            foreach (string k in back) known.Remove(k);
            Save();
        }
    }

    static string Num(float f) { return f.ToString("0.#####", System.Globalization.CultureInfo.InvariantCulture); }

    void Save()
    {
        List<string> lines = new List<string>();
        foreach (KeyValuePair<string, Entry> k in known) lines.Add(Num(k.Value.Own) + "\t" + Num(k.Value.Scale) + "\t" + Num(k.Value.Before) + "\t" + k.Key);
        if (lines.Count == 0) { System.IO.File.Delete(file); return; }
        // never half a file: a crash leaves the old one or the new one
        string next = file + ".new";
        System.IO.File.WriteAllLines(next, lines.ToArray());
        if (System.IO.File.Exists(file)) System.IO.File.Replace(next, file, null); else System.IO.File.Move(next, file);
    }

    void Load()
    {
        if (!System.IO.File.Exists(file)) return;
        foreach (string line in System.IO.File.ReadAllLines(file))
        {
            string[] p = line.Split(new char[] { '\t' }, 4);
            float own, scale, before;
            if (p.Length < 4 || !Parse(p[0], out own) || !Parse(p[1], out scale) || !Parse(p[2], out before) || scale <= 0 || before <= 0) continue;
            known[p[3]] = new Entry { Own = own, Scale = scale, Before = before, FromDisk = true };
        }
    }

    static bool Parse(string s, out float f)
    {
        return float.TryParse(s, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out f) && f >= 0 && f <= 1;
    }
}

// The real apps: "output id|process", on every output except virtual ones.
public class GlassDeckWindowsApps : IGlassDeckApps
{
    static readonly string self = System.Diagnostics.Process.GetCurrentProcess().ProcessName.ToLowerInvariant();

    public static string Key(string device, string app) { return device + "|" + app; }

    public Dictionary<string, float> Read()
    {
        Dictionary<string, float> all = new Dictionary<string, float>();
        foreach (GlassDeckAudioDevice d in GlassDeckAudio.Devices(0))
        {
            if (GlassDeckMixPick.IsVirtual(d.Name)) continue;
            string id = d.Id;
            GlassDeckAudio.EachSession(id, delegate (string app, string name, GlassDeckAudio.ISimpleAudioVolume vol, bool active)
            {
                float v;
                if (app != self && !all.ContainsKey(Key(id, app)) && vol.GetMasterVolume(out v) >= 0) all[Key(id, app)] = v;
            });
        }
        return all;
    }

    public void Write(string key, float volume)
    {
        int bar = key.LastIndexOf('|');
        string want = key.Substring(bar + 1);
        int n = 0;
        Guid none = Guid.Empty;
        GlassDeckAudio.EachSession(key.Substring(0, bar), delegate (string app, string name, GlassDeckAudio.ISimpleAudioVolume vol, bool active)
        {
            if (app == want && vol.SetMasterVolume(volume, ref none) >= 0) n++;
        });
        if (n == 0) throw new InvalidOperationException("That app isn't playing sound any more.");
    }
}

// A quiet beep, and an ear that hears only that beep.
public class GlassDeckBeep : IGlassDeckSource
{
    public const double Hz = 880;
    readonly int total;
    int at;
    public GlassDeckBeep(int ms) { total = ms * 48; }
    public long LengthMs { get { return total / 48; } }
    public int Read(float[] dst, int frames)
    {
        int n = Math.Min(frames, total - at);
        for (int i = 0; i < n; i++, at++)
        {
            double edge = Math.Min(1, Math.Min(at, total - at) / 960.0);
            dst[i * 2] = dst[i * 2 + 1] = (float)(0.4 * edge * Math.Sin(2 * Math.PI * Hz * at / 48000));
        }
        return n;
    }
    public void Dispose() { }

    // The level of the beep in this stretch (0..1), whatever else is in it.
    public static float Hear(float[] x, int frames)
    {
        double re = 0, im = 0;
        for (int i = 0; i < frames; i++)
        {
            double w = 2 * Math.PI * Hz * i / 48000;
            re += x[i * 2] * Math.Cos(w);
            im += x[i * 2] * Math.Sin(w);
        }
        return frames == 0 ? 0 : (float)(2 * Math.Sqrt(re * re + im * im) / frames);
    }
}

public class GlassDeckCheckLine { public string State, Text; public GlassDeckCheckLine(string s, string t) { State = s; Text = t; } }

// Listens to each step of the way and says in plain words what works.
// State: "wait", "ok" or "bad".
public class GlassDeckCheck
{
    public volatile GlassDeckCheckLine Mic = new GlassDeckCheckLine("wait", "Say something into your mic"),
        Cable = new GlassDeckCheckLine("wait", ""), Head = new GlassDeckCheckLine("wait", "");
    public volatile bool Done;
}

public class GlassDeckPlaying { public string Key; public long Position, Length; public bool Paused; }

// What GlassDeck.Mix.ps1 talks to.
public static class GlassDeckMix
{
    static readonly object gate = new object();
    static readonly AutoResetEvent look = new AutoResetEvent(false);
    static GlassDeckMixCore core = new GlassDeckMixCore();
    static GlassDeckEndpoint cable, mic, head;
    static GlassDeckMixStatus seen = new GlassDeckMixStatus();
    static Thread watcher;
    static bool on;
    static string cableId, cableName, micId, micName, headId, headName;

    public static void Levels(float micLevel, float friends, float headset)
    {
        core.MicLevel = micLevel; core.FriendsLevel = friends; core.HeadLevel = headset;
    }

    // Empty ids mean "choose for me". Safe to call again with the same values.
    public static void Configure(bool turnOn, string cId, string cName, string mId, string mName, string hId, string hName)
    {
        bool stop;
        lock (gate)
        {
            cableId = cId; cableName = cName; micId = mId; micName = mName; headId = hId; headName = hName;
            stop = on && !turnOn;
            on = turnOn;
            if (on && cable == null)
            {
                core.Mic.Reset(); core.Head.Reset();
                cable = new GlassDeckEndpoint("virtual mic", false, core.Render, delegate { });
                mic = new GlassDeckEndpoint("microphone", true, core.Mic.Push, core.Mic.Reset);
                head = new GlassDeckEndpoint("headset", false, core.Head.Pull, core.Head.Reset);
            }
            if (on && watcher == null)
            {
                watcher = new Thread(Watch);
                watcher.IsBackground = true;
                watcher.Name = "GlassDeck sound devices";
                watcher.SetApartmentState(ApartmentState.MTA);
                watcher.Start();
            }
        }
        if (stop) Close();
        look.Set();
    }

    static void Close()
    {
        StopAll();
        GlassDeckEndpoint[] all;
        lock (gate)
        {
            all = new GlassDeckEndpoint[] { cable, mic, head };
            cable = mic = head = null;
            seen = new GlassDeckMixStatus();
        }
        foreach (GlassDeckEndpoint e in all) if (e != null) e.Quit();
        foreach (GlassDeckEndpoint e in all) if (e != null) e.Join(1000);
    }

    public static void Shutdown() { lock (gate) on = false; Close(); }

    // Looks every second which devices are there. Plugging something in or
    // changing the Windows default is picked up here.
    static void Watch()
    {
        while (true)
        {
            look.WaitOne(1000);
            string ci, cn, mi, mn, hi, hn;
            lock (gate)
            {
                if (!on) continue;
                ci = cableId; cn = cableName; mi = micId; mn = micName; hi = headId; hn = headName;
            }
            try
            {
                List<GlassDeckAudioDevice> outs = GlassDeckAudio.Devices(0), ins = GlassDeckAudio.Devices(1);
                GlassDeckAudioDevice c = GlassDeckMixPick.Cable(outs, ci, cn);
                GlassDeckAudioDevice h = GlassDeckMixPick.Real(outs, hi, hn);
                GlassDeckAudioDevice m = GlassDeckMixPick.Real(ins, mi, mn);
                lock (gate)
                {
                    if (!on || cable == null) continue;
                    GlassDeckMixStatus s = new GlassDeckMixStatus();
                    if (c != null) { s.CableId = c.Id; s.CableName = c.Name; }
                    if (m != null) { s.MicId = m.Id; s.MicName = m.Name; }
                    if (h != null) { s.HeadId = h.Id; s.HeadName = h.Name; }
                    seen = s;
                    cable.Want(s.CableId);
                    // without the cable nobody listens: leave the mic and headset alone
                    mic.Want(c != null ? s.MicId : null);
                    head.Want(c != null ? s.HeadId : null);
                }
            }
            catch { }   // the audio service is restarting: look again in a second
        }
    }

    public static bool Ready { get { lock (gate) return on && cable != null && cable.Running; } }

    public static GlassDeckMixStatus Status()
    {
        lock (gate)
        {
            GlassDeckMixStatus s = new GlassDeckMixStatus();
            s.On = on;
            s.Ready = on && cable != null && cable.Running;
            s.CableId = seen.CableId; s.CableName = seen.CableName; s.CableState = cable != null ? cable.State : "off";
            s.MicId = seen.MicId; s.MicName = seen.MicName; s.MicState = mic != null ? mic.State : "off";
            s.HeadId = seen.HeadId; s.HeadName = seen.HeadName; s.HeadState = head != null ? head.State : "off";
            if (s.Ready)
            {
                s.MicPeak = core.MicPeak; s.FriendsPeak = core.CablePeak;
                s.MicGaps = core.Mic.Underruns; s.HeadGaps = core.Head.Underruns;
            }
            return s;
        }
    }

    // ----------------------------------------------------------- self-check
    const string BeepKey = "|check|";       // no file can have this name
    static volatile GlassDeckCheck check;

    public static GlassDeckCheck LastCheck { get { return check; } }

    public static void StartCheck()
    {
        GlassDeckCheck running = check;
        if (running != null && !running.Done) return;
        GlassDeckCheck c = new GlassDeckCheck();
        check = c;
        Thread t = new Thread(delegate ()
        {
            try { RunCheck(c); }
            catch (Exception e)
            {
                GlassDeckCheckLine bad = new GlassDeckCheckLine("bad", "The check itself failed: " + e.Message);
                if (c.Mic.State == "wait") c.Mic = bad;
                if (c.Cable.State == "wait") c.Cable = bad;
                if (c.Head.State == "wait") c.Head = bad;
            }
            c.Done = true;
        });
        t.IsBackground = true;
        t.Name = "GlassDeck check";
        t.SetApartmentState(ApartmentState.MTA);
        t.Start();
    }

    // What a device that isn't running means, in words.
    public static string Trouble(string what, string state)
    {
        if (state == "ok") return null;
        if (state == "missing") return "Windows doesn't see the " + what + ". Is it plugged in, and is the right one picked above?";
        if (state == "blocked") return "Windows blocks the " + what + ". On the PC, open Settings, Privacy & security, Microphone, and let desktop apps use it.";
        if (state == "opening") return "The " + what + " doesn't start. Unplug it, plug it in again and check once more.";
        if (state == GlassDeckBusy.Voicemeeter) return "VoiceMeeter keeps the " + what + " for itself, so GlassDeck can't use it. On the PC, open VoiceMeeter, click Menu and shut it down. Then check again.";
        if (state == GlassDeckBusy.Other) return "Another app keeps the " + what + " for itself, so GlassDeck can't use it. Close music, recording and streaming apps on the PC, then check again.";
        return "The " + what + " doesn't work: " + state;
    }

    // Another app that is sending sound into the cable right now, or null.
    static string AlsoPlaying(string cable)
    {
        string self = System.Diagnostics.Process.GetCurrentProcess().ProcessName.ToLowerInvariant(), found = null;
        try
        {
            GlassDeckAudio.EachSession(cable, delegate (string app, string name, GlassDeckAudio.ISimpleAudioVolume vol, bool active)
            {
                if (active && app != self && app != "system") found = name;
            });
        }
        catch { }
        return found;
    }

    static void RunCheck(GlassDeckCheck c)
    {
        for (int i = 0; i < 30; i++)        // it may have been turned on just now
        {
            GlassDeckMixStatus w = Status();
            if (w.CableState == "ok" && w.MicState == "ok" && w.HeadState == "ok") break;
            Thread.Sleep(100);
        }
        GlassDeckMixStatus s = Status();
        string no = Trouble("virtual microphone", s.CableState);
        if (no != null)
        {
            c.Cable = new GlassDeckCheckLine("bad", no);
            c.Mic = c.Head = new GlassDeckCheckLine("bad", "Not checked: the virtual microphone has to work first.");
            return;
        }

        List<GlassDeckAudioDevice> outs = GlassDeckAudio.Devices(0), ins = GlassDeckAudio.Devices(1);
        string chosenMic, chosenHead;
        lock (gate) { chosenMic = micId; chosenHead = headId; }
        string micGuess = GlassDeckMixPick.Guessed(ins, chosenMic), headGuess = GlassDeckMixPick.Guessed(outs, chosenHead);
        string speaker = GlassDeckMixPick.Speaker(outs, GlassDeckBusy.VoicemeeterRuns());

        no = Trouble("microphone", s.MicState);
        if (no != null) c.Mic = new GlassDeckCheckLine("bad", no);
        else
        {
            bool heard = false;
            for (int i = 0; i < 80 && !heard; i++) { heard = core.MicRaw > 0.02f; if (!heard) Thread.Sleep(100); }
            c.Mic = micGuess != null ? new GlassDeckCheckLine("bad", "Windows uses " + micGuess + " as its microphone, so GlassDeck had to guess and took " + s.MicName + ". Pick your own microphone above.")
                : !heard ? new GlassDeckCheckLine("bad", s.MicName + " is on but silent. Check the mute button on the mic or headset, and Microphone in the mixer.")
                : core.MicLevel < 0.01f ? new GlassDeckCheckLine("bad", "Your mic works, but My mic in the mixer is at 0, so friends can't hear it.")
                : new GlassDeckCheckLine("ok", "Your mic is heard: " + s.MicName);
        }

        // one beep, listened for at the far end of the cable and at the headset
        GlassDeckAudioDevice end = GlassDeckMixPick.OtherEnd(ins, s.CableName);
        float atEnd = 0, atHead = 0, volume = 1;
        bool muted = false;
        object hear = new object();
        GlassDeckEndpoint ear = null;
        if (end != null)
        {
            ear = new GlassDeckEndpoint("check", true, delegate (float[] x, int n) { float h = GlassDeckBeep.Hear(x, n); lock (hear) atEnd = Math.Max(atEnd, h); }, delegate { });
            ear.Want(end.Id);
            for (int i = 0; i < 20 && !ear.Running; i++) Thread.Sleep(100);
        }
        string earState = ear == null ? "missing" : ear.State;
        string headNo = Trouble("headset", s.HeadState);
        GlassDeckVoice beep = new GlassDeckVoice(BeepKey, delegate { return new GlassDeckBeep(800); }, 1);
        beep.WaitOpen(1000);
        lock (hear) atEnd = 0;
        core.Add(beep);
        for (int i = 0; i < 24; i++)
        {
            Thread.Sleep(50);
            if (headNo != null) continue;
            float p;
            try { GlassDeckAudio.OutputNow(s.HeadId, out p, out volume, out muted); atHead = Math.Max(atHead, p); } catch { }
        }
        if (ear != null) { ear.Quit(); ear.Join(1000); }
        float end2;
        lock (hear) end2 = atEnd;

        string also = AlsoPlaying(s.CableId);
        c.Cable = also != null ? new GlassDeckCheckLine("bad", also + " also plays into the virtual microphone, so friends hear that too. Pick your headset as the speaker in that app.")
            : end2 > 0.002f ? new GlassDeckCheckLine("ok", "The beep came out of " + end.Name + ". Pick that one in Discord.")
            : core.FriendsLevel < 0.01f ? new GlassDeckCheckLine("bad", "Soundboard to friends is at 0 in the mixer, so friends hear no sounds.")
            : end == null ? new GlassDeckCheckLine("bad", "The recording side of the virtual microphone is missing. Restart the PC, or run install.cmd again.")
            : earState != "ok" ? new GlassDeckCheckLine("bad", Trouble("recording side of the virtual microphone", earState))
            : new GlassDeckCheckLine("bad", "The beep went into the virtual microphone but didn't come out. Restart the PC and check again.");
        c.Head = headNo != null ? new GlassDeckCheckLine("bad", headNo)
            : speaker != null ? new GlassDeckCheckLine("bad", speaker)
            : headGuess != null ? new GlassDeckCheckLine("bad", "Windows uses " + headGuess + " as its speaker, so GlassDeck had to guess and took " + s.HeadName + ". Pick your own headset above.")
            : muted || volume < 0.01f ? new GlassDeckCheckLine("bad", s.HeadName + " is muted or at 0 in Windows.")
            : core.HeadLevel < 0.01f ? new GlassDeckCheckLine("bad", "Soundboard in my headset is at 0 in the mixer.")
            : atHead > 0.001f ? new GlassDeckCheckLine("ok", "Sound is playing on " + s.HeadName + ". If you didn't hear a beep, pick another headset above.")
            : new GlassDeckCheckLine("bad", "The beep didn't reach " + s.HeadName + ". Pick another headset above, or unplug it and plug it in again.");
    }

    // ---------------------------------------------------------------- pads
    public static void Play(string key, string path, float gain)
    {
        Stop(key);
        GlassDeckVoice v = new GlassDeckVoice(key, delegate { return new GlassDeckFileSource(path); }, gain);
        if (!v.WaitOpen(3000))
        {
            string why = v.Error;
            v.Stop(0);
            throw new InvalidOperationException(why ?? "The file took too long to open.");
        }
        core.Add(v);
    }

    public static bool Pause(string key, bool paused)
    {
        GlassDeckVoice v = core.Find(key);
        if (v != null) v.Paused = paused;
        return v != null;
    }

    public static void Gain(string key, float gain)
    {
        GlassDeckVoice v = core.Find(key);
        if (v != null) v.Gain = gain;
    }

    // Returns once the file is closed (or after half a second).
    public static void Stop(string key)
    {
        GlassDeckVoice v = core.Find(key);
        if (v == null) return;
        v.Stop(500);
        if (!Ready) core.Remove(v);     // nothing is mixing, so nothing would fade it
    }

    public static void StopAll() { foreach (GlassDeckVoice v in core.Voices()) Stop(v.Key); }

    public static List<GlassDeckPlaying> Playing()
    {
        List<GlassDeckPlaying> list = new List<GlassDeckPlaying>();
        // the cable went away in the middle of a sound: it can't finish
        if (!Ready) { StopAll(); return list; }
        foreach (GlassDeckVoice v in core.Voices())
        {
            if (v.Key == BeepKey) continue;
            GlassDeckPlaying p = new GlassDeckPlaying();
            p.Key = v.Key; p.Position = v.PositionMs; p.Length = v.LengthMs; p.Paused = v.Paused;
            list.Add(p);
        }
        return list;
    }
}
