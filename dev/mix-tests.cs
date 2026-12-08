// Tests for pc/GlassDeck.Mix.cs that need no sound hardware. CI compiles this
// together with the two pc/ files in Windows PowerShell 5.1 and calls Run().
using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;

public static class GlassDeckMixTests
{
    static List<string> log;

    static void That(bool ok, string what) { if (!ok) throw new Exception("FAILED: " + what + "\nPassed before that:\n" + string.Join("\n", log.ToArray())); }
    static void Say(string s) { log.Add(s); }

    class Tone : IGlassDeckSource
    {
        readonly int total; readonly float value; int at;
        public bool Closed;
        public Tone(int frames, float value) { total = frames; this.value = value; }
        public long LengthMs { get { return total / 48; } }
        public int Read(float[] dst, int frames)
        {
            int n = Math.Min(frames, total - at);
            for (int i = 0; i < n * 2; i++) dst[i] = value;
            at += n;
            return n;
        }
        public void Dispose() { Closed = true; }
    }

    public static string[] Run(string soundFolder)
    {
        log = new List<string>();
        Ring();
        foreach (int ppm in new int[] { 0, 300, -300, 2000, -2000 }) Drift(ppm);
        Unplug();
        Voice();
        Mix();
        Limiter();
        Pick();
        PcLevel();
        Beep();
        foreach (string f in new string[] { "tone.wav", "tone.mp3", "tone.m4a" }) Decode(Path.Combine(soundFolder, f));
        BadFile(soundFolder);
        NoCable();
        return log.ToArray();
    }

    static void Ring()
    {
        GlassDeckRing r = new GlassDeckRing(10);
        float[] x = new float[14], y = new float[20];
        int wrote = 0, read = 0;
        for (int round = 0; round < 50; round++)
        {
            for (int i = 0; i < 7; i++) { x[i * 2] = wrote + i; x[i * 2 + 1] = -(wrote + i); }
            wrote += r.Write(x, 7);
            int n = r.Read(y, 5);
            for (int i = 0; i < n; i++) That(y[i * 2] == read + i && y[i * 2 + 1] == -(read + i), "ring keeps order");
            read += n;
        }
        That(r.Count == wrote - read && r.Count + r.Free == 10, "ring counts");
        Say("ring: " + wrote + " frames in order");
    }

    // Ten minutes of a 440 Hz tone between two clocks that disagree, with
    // wake-ups up to 4 ms late. No gap, no jump, and the queue stays short.
    static void Drift(int ppm)
    {
        GlassDeckLine line = new GlassDeckLine(1200);
        Random rnd = new Random(1);
        float[] x = new float[960], y = new float[960];
        double inPeriod = 0.01 / (1 + ppm / 1e6);
        double nextIn = 0, nextOut = 0.002, phase = 0;
        long ins = 0, outs = 0;
        float last = 0, jump = 0, peak = 0;
        int max = 0, min = int.MaxValue;
        while (outs < 60000)
        {
            if (nextIn <= nextOut)
            {
                for (int i = 0; i < 480; i++)
                {
                    x[i * 2] = x[i * 2 + 1] = (float)(0.5 * Math.Sin(phase));
                    phase += 2 * Math.PI * 440 / 48000;
                }
                line.Push(x, 480);
                ins++;
                nextIn = ins * inPeriod + rnd.NextDouble() * 0.004;
            }
            else
            {
                if (outs > 2000) { max = Math.Max(max, line.Fill); min = Math.Min(min, line.Fill); }
                line.Pull(y, 480);
                for (int i = 0; i < 480; i++)
                {
                    if (outs > 100) jump = Math.Max(jump, Math.Abs(y[i * 2] - last));
                    last = y[i * 2];
                    if (outs > 100) peak = Math.Max(peak, Math.Abs(last));
                }
                outs++;
                nextOut = 0.002 + outs * 0.01 + rnd.NextDouble() * 0.004;
            }
        }
        string what = "drift " + ppm + " ppm: gaps " + line.Underruns + ", skips " + line.Overruns + ", queue " + min + ".." + max + " frames, biggest step " + jump.ToString("0.0000") + ", peak " + peak.ToString("0.000");
        Say(what);
        That(line.Underruns == 0 && line.Overruns == 0, what);
        That(jump < 0.032, what);                   // the tone itself steps by 0.0288
        That(peak > 0.495 && peak < 0.505, what);
        That(max < 3000, what);                     // under 63 ms
    }

    static void Unplug()
    {
        GlassDeckLine line = new GlassDeckLine(1200);
        float[] x = new float[960], y = new float[960];
        for (int i = 0; i < 960; i++) x[i] = 0.5f;
        for (int i = 0; i < 20; i++) { line.Push(x, 480); line.Pull(y, 480); }
        line.Push(x, 480); line.Push(x, 480); line.Push(x, 480);
        for (int i = 0; i < 20; i++) line.Pull(y, 480);
        That(y[0] == 0 && y[959] == 0, "silence after the device is gone");
        line.Reset();
        for (int i = 0; i < 20; i++) { line.Push(x, 480); line.Pull(y, 480); }
        That(Math.Abs(y[959] - 0.5f) < 0.001, "sound again after it is back");
        // the reader stalls for two seconds: the line jumps back to now
        for (int i = 0; i < 200; i++) line.Push(x, 480);
        That(line.Fill <= 1200 * 6 && line.Overruns > 0, "a stalled reader doesn't build up delay");
        Say("unplug: silent, then back; stall keeps " + line.Fill + " frames");
    }

    static void Voice()
    {
        Tone src = new Tone(24000, 0.5f);
        GlassDeckVoice v = new GlassDeckVoice("a", delegate { return src; }, 1);
        That(v.WaitOpen(2000), "voice opens");
        Thread.Sleep(100);
        That(v.LengthMs == 500, "length");
        float[] y = new float[960];
        for (int i = 0; i < 10; i++) { Array.Clear(y, 0, 960); v.MixInto(y, 480); }
        That(v.PositionMs == 100 && y[0] == 0.5f, "plays at its volume");
        v.Paused = true;
        for (int i = 0; i < 10; i++) { Array.Clear(y, 0, 960); v.MixInto(y, 480); }
        That(v.PositionMs == 110 && y[0] == 0 && !v.Done, "pause fades out and holds its place");
        v.Paused = false; v.Gain = 0.5f;
        for (int i = 0; i < 2; i++) { Array.Clear(y, 0, 960); v.MixInto(y, 480); }
        That(v.PositionMs == 130 && y[959] == 0.25f, "resumes, with a new volume");
        for (int i = 0; i < 60 && !v.Done; i++) v.MixInto(y, 480);
        That(v.Done && v.PositionMs == 500, "ends by itself");
        That(src.Closed, "file closed at the end");

        Tone longer = new Tone(48000 * 60, 0.5f);
        v = new GlassDeckVoice("b", delegate { return longer; }, 1);
        That(v.WaitOpen(2000), "long voice opens");
        v.MixInto(y, 480);
        That(v.Stop(2000) && longer.Closed, "stop closes the file");
        v.MixInto(y, 480); v.MixInto(y, 480);
        That(v.Done, "stop ends the voice");

        v = new GlassDeckVoice("c", delegate { throw new Exception("no such sound"); }, 1);
        That(!v.WaitOpen(2000) && v.Error == "no such sound", "an unreadable file says why");
        Say("voice: play, pause, resume, volume, end, stop, error");
    }

    static void Mix()
    {
        GlassDeckMixCore core = new GlassDeckMixCore();
        core.MicLevel = 0.5f; core.FriendsLevel = 0.5f; core.HeadLevel = 1;
        GlassDeckVoice v = new GlassDeckVoice("a", delegate { return new Tone(40000, 0.4f); }, 1);
        That(v.WaitOpen(2000), "voice opens");
        Thread.Sleep(100);
        core.Add(v);
        float[] micIn = new float[960], cable = new float[960], head = new float[960];
        for (int i = 0; i < 960; i++) micIn[i] = 0.2f;
        for (int i = 0; i < 30; i++) { core.Mic.Push(micIn, 480); core.Render(cable, 480); core.Head.Pull(head, 480); }
        Say("mix: cable " + cable[900] + " (mic 0.2 x 0.5 + sound 0.4 x 0.5), headset " + head[900] + " (sound only)");
        That(Math.Abs(cable[900] - 0.3f) < 0.002, "friends hear mic and sound at their own levels");
        That(Math.Abs(head[900] - 0.4f) < 0.002, "the headset hears the sound alone");
        core.MicLevel = 0;
        for (int i = 0; i < 5; i++) { core.Mic.Push(micIn, 480); core.Render(cable, 480); core.Head.Pull(head, 480); }
        That(Math.Abs(cable[900] - 0.2f) < 0.002, "mic at 0 leaves the sound");
        // odd block sizes, and the mic unplugged: the sound carries on
        for (int i = 0; i < 20; i++) { core.Render(cable, 441); core.Head.Pull(head, 441); }
        That(Math.Abs(cable[600] - 0.2f) < 0.002, "sound goes on without a mic");
        for (int i = 0; i < 200; i++) core.Render(cable, 480);
        That(core.Voices().Count == 0 && cable[900] == 0, "finished sounds are dropped");
    }

    static void Limiter()
    {
        GlassDeckMixCore core = new GlassDeckMixCore();
        core.FriendsLevel = 1; core.HeadLevel = 1;
        for (int k = 0; k < 4; k++)
        {
            GlassDeckVoice v = new GlassDeckVoice("v" + k, delegate { return new Tone(40000, 0.9f); }, 1);
            That(v.WaitOpen(2000), "voice opens");
            core.Add(v);
        }
        Thread.Sleep(100);
        float[] y = new float[960];
        float top = 0;
        for (int i = 0; i < 50; i++) { core.Render(y, 480); foreach (float f in y) top = Math.Max(top, Math.Abs(f)); }
        That(top > 0.9f && top <= 0.9701f, "four loud sounds stay below full scale, got " + top);
        Say("limiter: four sounds of 0.9 peak at " + top);
    }

    static GlassDeckAudioDevice Dev(string id, string name, bool def)
    {
        GlassDeckAudioDevice d = new GlassDeckAudioDevice();
        d.Id = id; d.Name = name; d.IsDefault = def;
        return d;
    }

    static string IdOf(GlassDeckAudioDevice d) { return d == null ? "none" : d.Id; }

    static void Pick()
    {
        GlassDeckAudioDevice[] outs = {
            Dev("16", "CABLE In 16ch (VB-Audio Virtual Cable)", false), Dev("ci", "CABLE Input (VB-Audio Virtual Cable)", true),
            Dev("hs", "Headphones (HyperX Cloud II)", false), Dev("vm", "Voicemeeter Input (VB-Audio Voicemeeter VAIO)", false) };
        GlassDeckAudioDevice[] ins = { Dev("co", "CABLE Output (VB-Audio Virtual Cable)", true), Dev("mic", "Microphone (4-ME6S)", false) };
        GlassDeckAudioDevice[] plain = { Dev("hs", "Headphones (HyperX Cloud II)", true) };
        That(IdOf(GlassDeckMixPick.Cable(outs, "", "")) == "ci", "finds CABLE Input");
        That(IdOf(GlassDeckMixPick.Cable(outs, "vm", "")) == "vm", "keeps another virtual device that was chosen");
        That(IdOf(GlassDeckMixPick.Cable(outs, "hs", "")) == "ci", "never plays the mic into a headset");
        That(IdOf(GlassDeckMixPick.Cable(plain, "", "")) == "none", "no cable, no mixer");
        That(IdOf(GlassDeckMixPick.Real(ins, "", "")) == "mic", "skips the cable as default mic");
        That(IdOf(GlassDeckMixPick.Real(outs, "", "")) == "hs", "skips the cable as default headset");
        That(IdOf(GlassDeckMixPick.Real(ins, "co", "CABLE Output (VB-Audio Virtual Cable)")) == "none", "refuses the cable as mic");
        That(IdOf(GlassDeckMixPick.Real(ins, "old", "Microphone (4-ME6S)")) == "mic", "same mic in another USB port");
        That(IdOf(GlassDeckMixPick.Real(plain, "gone", "Other headset")) == "none", "waits for the chosen headset");
        That(GlassDeckMixPick.Undo(outs, "ci", "hs", "") == "hs", "the cable became the default: back to the headset");
        That(GlassDeckMixPick.Undo(outs, "ci", "old", "Headphones (HyperX Cloud II)") == "hs", "also under a new id");
        That(GlassDeckMixPick.Undo(outs, "hs", "other", "") == null, "a real default is left alone");
        That(GlassDeckMixPick.Undo(outs, "ci", "gone", "Gone") == null && GlassDeckMixPick.Undo(outs, "ci", "ci", "") == null, "nothing better: leave it");
        That(GlassDeckMixPick.Undo(outs, "ci", "vm", "") == "vm", "VoiceMeeter was the default: back to VoiceMeeter");
        That(GlassDeckMixPick.Undo(outs, "vm", "hs", "") == null, "VoiceMeeter chosen since: left alone");
        Voicemeeter();
        Say("devices: picks and refusals");
    }

    // Windows as PC audio sees it: volumes that outlive GlassDeck.
    class FakeApps : IGlassDeckApps
    {
        public Dictionary<string, float> Volumes = new Dictionary<string, float>();
        public HashSet<string> Closed = new HashSet<string>();
        public int DieAfter = -1;       // the process is killed before write number n
        public Dictionary<string, float> Read()
        {
            Dictionary<string, float> now = new Dictionary<string, float>();
            foreach (KeyValuePair<string, float> v in Volumes) if (!Closed.Contains(v.Key)) now[v.Key] = v.Value;
            return now;
        }
        public void Write(string app, float volume)
        {
            if (DieAfter == 0) throw new ThreadInterruptedException("killed");
            if (DieAfter > 0) DieAfter--;
            if (Closed.Contains(app) || !Volumes.ContainsKey(app)) throw new InvalidOperationException("gone");
            Volumes[app] = volume;
        }
        public string Text()
        {
            List<string> t = new List<string>();
            foreach (KeyValuePair<string, float> v in Volumes) t.Add(v.Key + " " + v.Value.ToString("0.00", System.Globalization.CultureInfo.InvariantCulture));
            return string.Join(", ", t.ToArray());
        }
    }

    static void PcLevel()
    {
        string file = Path.Combine(Path.GetTempPath(), "glassdeck-volumes-test.txt");
        File.Delete(file);
        FakeApps w = new FakeApps();
        w.Volumes["o|discord"] = 1; w.Volumes["o|spotify"] = 0.6f;
        GlassDeckPcLevel pc = new GlassDeckPcLevel(w, file);
        pc.Tick();
        That(w.Text() == "o|discord 1.00, o|spotify 0.60" && !File.Exists(file), "untouched at 100");
        pc.Set(0.5f); pc.Tick();
        That(w.Text() == "o|discord 0.50, o|spotify 0.30", "half: " + w.Text());
        That(Math.Abs(pc.Own("o|spotify", 0.3f) - 0.6f) < 0.001, "the slider still shows the app's own level");
        pc.SetOwn("o|spotify", 0.8f);
        That(w.Text() == "o|discord 0.50, o|spotify 0.40", "its slider sets the app's own level");
        w.Volumes["o|game"] = 0.9f; pc.Tick();
        That(w.Text().EndsWith("o|game 0.45"), "an app that starts later");
        w.Volumes["o|game"] = 0.2f; pc.Tick();
        That(w.Text().EndsWith("o|game 0.20") && Math.Abs(pc.Own("o|game", 0.2f) - 0.4f) < 0.001, "a change in Windows is kept");
        pc.Set(0); pc.Tick(); pc.Set(0.5f); pc.Tick();
        That(w.Text() == "o|discord 0.50, o|spotify 0.40, o|game 0.20", "back up from 0: " + w.Text());

        // spotify is closed while everything is put back, and opens later
        w.Closed.Add("o|spotify"); pc.Set(1); pc.Tick();
        That(w.Text() == "o|discord 1.00, o|spotify 0.40, o|game 0.40" && File.Exists(file), "closed app is still noted");
        pc = new GlassDeckPcLevel(w, file); w.Closed.Clear(); pc.Tick();
        That(w.Text() == "o|discord 1.00, o|spotify 0.80, o|game 0.40" && !File.Exists(file), "and repaired later: " + w.Text());

        // moved in Windows, then killed: the new level is on disk
        w = new FakeApps(); w.Volumes["a"] = 0.8f;
        pc = new GlassDeckPcLevel(w, file); pc.Set(0.5f); pc.Tick();
        w.Volumes["a"] = 0.3f; pc.Tick();
        pc = new GlassDeckPcLevel(w, file); pc.Tick();
        That(w.Text() == "a 0.60" && !File.Exists(file), "moved, then killed: " + w.Text());
        // an old note, and the person fixed the volume while GlassDeck was away
        pc = new GlassDeckPcLevel(w, file); pc.Set(0.5f); pc.Tick();
        w.Volumes["a"] = 0.45f;
        pc = new GlassDeckPcLevel(w, file); pc.Tick();
        That(w.Text() == "a 0.45" && !File.Exists(file), "an old note doesn't make it louder: " + w.Text());

        // killed at every possible moment, from every level to every level
        float[] levels = { 1, 0.5f, 0.2f, 0.01f };
        int deaths = 0;
        foreach (float from in levels) foreach (float to in levels) for (int die = 0; die <= 3; die++)
        {
            w = new FakeApps();
            w.Volumes["a"] = 1; w.Volumes["b"] = 0.7f; w.Volumes["c"] = 0.35f;
            File.Delete(file);
            pc = new GlassDeckPcLevel(w, file); pc.Set(from); pc.Tick();
            // the plan is on disk, "die" apps were changed, then nothing more
            string before = File.Exists(file) ? File.ReadAllText(file) : null;
            FakeApps dry = new FakeApps();
            foreach (KeyValuePair<string, float> v in w.Volumes) dry.Volumes[v.Key] = v.Value;
            string plan = PlanOf(dry, file, before, to);
            w.DieAfter = die;
            foreach (KeyValuePair<string, float> v in dry.Volumes) { try { w.Write(v.Key, v.Value); } catch (ThreadInterruptedException) { break; } }
            w.DieAfter = -1;
            if (plan == null) File.Delete(file); else File.WriteAllText(file, plan);
            pc = new GlassDeckPcLevel(w, file); pc.Tick();      // the next start, with voice chat off
            That(w.Text() == "a 1.00, b 0.70, c 0.35" && !File.Exists(file), "killed after " + die + " apps going " + from + " -> " + to + ": " + w.Text());
            deaths++;
        }
        Say("PC audio: scales, follows, and is repaired after " + deaths + " kills");
    }

    // The file as it is on disk just before the first volume changes.
    static string PlanOf(FakeApps dry, string file, string before, float to)
    {
        string plan = before;
        Spy spy = new Spy(dry, delegate { if (File.Exists(file)) plan = File.ReadAllText(file); });
        GlassDeckPcLevel pc = new GlassDeckPcLevel(spy, file);
        pc.Set(to); pc.Tick();
        return plan;
    }

    class Spy : IGlassDeckApps
    {
        readonly FakeApps apps; readonly Action first; bool seen;
        public Spy(FakeApps apps, Action first) { this.apps = apps; this.first = first; }
        public Dictionary<string, float> Read() { return apps.Read(); }
        public void Write(string app, float volume) { if (!seen) first(); seen = true; apps.Write(app, volume); }
    }

    static void Voicemeeter()
    {
        GlassDeckAudioDevice lg = Dev("lg", "LG ULTRAGEAR (NVIDIA High Definition Audio)", false), hs = Dev("hs", "Headset (USB)", false);
        GlassDeckAudioDevice vm = Dev("vm", "Voicemeeter Input (VB-Audio Voicemeeter VAIO)", true), ci = Dev("ci", "CABLE Input (VB-Audio Virtual Cable)", true);
        That(GlassDeckMixPick.Guessed(new[] { lg, hs, vm }, "") == vm.Name, "two real ones and VoiceMeeter is the default: a guess");
        That(GlassDeckMixPick.Guessed(new[] { lg, hs, vm }, "hs") == null && GlassDeckMixPick.Guessed(new[] { hs, vm }, "") == null, "chosen, or only one: no guess");
        That(GlassDeckMixPick.Guessed(new[] { lg, Dev("h2", "Headset", true) }, "") == null, "a real default: no guess");
        That(GlassDeckMixPick.Speaker(new[] { hs, vm }, true) == null, "VoiceMeeter runs: the PC has sound");
        That(GlassDeckMixPick.Speaker(new[] { hs, vm }, false).Contains("VoiceMeeter, which is closed"), "VoiceMeeter closed: the PC is silent");
        That(GlassDeckMixPick.Speaker(new[] { hs, ci }, true).Contains("friends hear your whole PC"), "the cable is the speaker");
        foreach (string p in new[] { "voicemeeter", "voicemeeterpro", "voicemeeter8", "voicemeeter8x64", "voicemeeter_x64", "VoicemeeterPro_x64" }) That(GlassDeckBusy.IsVoicemeeter(p), p);
        That(!GlassDeckBusy.IsVoicemeeter("VoicemeeterMacroButtons") && !GlassDeckBusy.IsVoicemeeter("discord"), "not the mixer itself");
        int inUse = unchecked((int)0x8889000A), failed = unchecked((int)0x8889000F), gone = unchecked((int)0x88890004);
        That(GlassDeckBusy.Why(inUse, true) == GlassDeckBusy.Voicemeeter && GlassDeckBusy.Why(failed, true) == GlassDeckBusy.Voicemeeter, "VoiceMeeter holds it");
        That(GlassDeckBusy.Why(inUse, false) == GlassDeckBusy.Other && GlassDeckBusy.Why(failed, false) == null && GlassDeckBusy.Why(gone, true) == null, "VoiceMeeter isn't blamed for the rest");
        That(GlassDeckMix.Trouble("headset", GlassDeckBusy.Voicemeeter).StartsWith("VoiceMeeter keeps the headset for itself"), "and the check says so");
    }

    static void Beep()
    {
        float[] x = new float[960];
        GlassDeckBeep b = new GlassDeckBeep(800);
        float most = 0; int n, total = 0;
        while ((n = b.Read(x, 480)) > 0) { most = Math.Max(most, GlassDeckBeep.Hear(x, n)); total += n; }
        That(total == 38400 && most > 0.35 && most < 0.45, "hears the beep: " + most);
        for (int i = 0; i < 480; i++) x[i * 2] = x[i * 2 + 1] = (float)(0.5 * Math.Sin(2 * Math.PI * 200 * i / 48000));
        That(GlassDeckBeep.Hear(x, 480) < 0.03, "a low hum is not the beep: " + GlassDeckBeep.Hear(x, 480));
        Array.Clear(x, 0, 960);
        That(GlassDeckBeep.Hear(x, 480) == 0, "silence is not the beep");
        GlassDeckAudioDevice[] ins = { Dev("m", "Microphone (4-ME6S)", true), Dev("v", "Voicemeeter Out B1 (VB-Audio Voicemeeter VAIO)", false), Dev("co", "CABLE Output (VB-Audio Virtual Cable)", false) };
        That(IdOf(GlassDeckMixPick.OtherEnd(ins, "CABLE Input (VB-Audio Virtual Cable)")) == "co", "finds the far end of the cable");
        That(GlassDeckMix.Trouble("headset", "ok") == null && GlassDeckMix.Trouble("microphone", "blocked").Contains("Privacy"), "words for trouble");
        Say("check: hears its own beep (" + most.ToString("0.00") + ") and nothing else");
    }

    static void Decode(string path)
    {
        using (GlassDeckFileSource s = new GlassDeckFileSource(path))
        {
            float[] y = new float[2000];
            int total = 0, n, crossings = 0;
            float peak = 0;
            bool low = false;
            while ((n = s.Read(y, 1000)) > 0)
            {
                int from = total;
                total += n;
                for (int i = 0; i < n; i++)
                {
                    float v = y[i * 2];
                    That(Math.Abs(v - y[i * 2 + 1]) < 0.001, "mono plays on both sides");
                    // loud swings only: encoders pad with noise that crosses zero too
                    if (v < -0.1f) low = true;
                    else if (v > 0.1f && low) { crossings++; low = false; }
                    // the middle: encoders overshoot where a tone starts and stops
                    if (from + i > 8000 && from + i < 16000) peak = Math.Max(peak, Math.Abs(v));
                }
            }
            string what = Path.GetFileName(path) + ": " + total + " frames, length " + s.LengthMs + " ms, " + crossings + " cycles, peak " + peak.ToString("0.00");
            Say(what);
            That(total > 22500 && total < 29000, what);             // half a second at 48 kHz, plus encoder padding
            That(crossings > 215 && crossings < 223, what);         // 440 Hz stays 440 Hz after 44.1 -> 48 kHz
            That(s.LengthMs > 450 && s.LengthMs < 620, what);
            That(peak > 0.45 && peak < 0.55, what);
        }
        File.Open(path, FileMode.Open, FileAccess.Read, FileShare.None).Dispose();  // really closed
    }

    static void BadFile(string folder)
    {
        string bad = Path.Combine(Path.GetTempPath(), "glassdeck-bad.mp3");
        File.WriteAllText(bad, "this is not a sound");
        try { new GlassDeckFileSource(bad).Dispose(); That(false, "junk was accepted"); }
        catch (InvalidOperationException e) { Say("junk file: " + e.Message); }
        File.Delete(bad);
    }

    // CI machines have no cable: the mixer must say so and stop quickly.
    static void NoCable()
    {
        GlassDeckMix.Configure(true, "", "", "", "", "", "");
        Thread.Sleep(1500);
        GlassDeckMixStatus s = GlassDeckMix.Status();
        Say("no cable: on " + s.On + ", ready " + s.Ready + ", cable " + s.CableState + ", mic " + s.MicState + ", headset " + s.HeadState);
        That(s.On && !s.Ready && s.CableState == "missing" && s.MicState == "missing", "no cable is reported");
        That(GlassDeckMix.Playing().Count == 0, "nothing plays");
        DateTime t = DateTime.UtcNow;
        GlassDeckMix.Configure(false, "", "", "", "", "", "");
        That((DateTime.UtcNow - t).TotalSeconds < 2 && !GlassDeckMix.Status().On, "turns off quickly");
    }
}
