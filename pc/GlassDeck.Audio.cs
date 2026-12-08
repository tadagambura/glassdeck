// Sound for the GlassDeck server: the mixer (Windows Core Audio) and the
// soundboard (MCI playback). Compiled at start-up by Add-Type (C# 5).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;

public class GlassDeckAudioDevice
{
    public string Id;
    public string Name;
    public bool IsDefault;
}

public class GlassDeckAudioApp
{
    public string Key;      // process name, lower case ("system" for system sounds)
    public string Name;     // what the mixer shows
    public float Volume;    // 0..1
    public bool Muted;
    public bool Active;     // making sound right now
}

public static class GlassDeckAudio
{
    // ------------------------------------------------------------ COM types
    const int CLSCTX_ALL = 23;
    const int DEVICE_STATE_ACTIVE = 1;
    static Guid NoContext = Guid.Empty;

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    class MMDeviceEnumeratorCom { }

    [ComImport, Guid("870af99c-171d-4f9e-af0d-e63df40c2bc9")]
    class PolicyConfigCom { }

    [Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator
    {
        [PreserveSig] int EnumAudioEndpoints(int dataFlow, int stateMask, out IMMDeviceCollection devices);
        [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
        [PreserveSig] int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string id, out IMMDevice device);
        [PreserveSig] int RegisterEndpointNotificationCallback(IntPtr client);
        [PreserveSig] int UnregisterEndpointNotificationCallback(IntPtr client);
    }

    [Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection
    {
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int Item(int index, out IMMDevice device);
    }

    [Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice
    {
        [PreserveSig] int Activate(ref Guid iid, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
        [PreserveSig] int OpenPropertyStore(int access, out IPropertyStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetState(out int state);
    }

    [StructLayout(LayoutKind.Sequential)]
    struct PROPERTYKEY { public Guid fmtid; public int pid; }

    [StructLayout(LayoutKind.Sequential)]
    struct PROPVARIANT { public ushort vt; public ushort r1, r2, r3; public IntPtr p; public IntPtr p2; }

    [Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore
    {
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int GetAt(int index, out PROPERTYKEY key);
        [PreserveSig] int GetValue(ref PROPERTYKEY key, out PROPVARIANT value);
        [PreserveSig] int SetValue(ref PROPERTYKEY key, ref PROPVARIANT value);
        [PreserveSig] int Commit();
    }

    [Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioEndpointVolume
    {
        [PreserveSig] int RegisterControlChangeNotify(IntPtr notify);
        [PreserveSig] int UnregisterControlChangeNotify(IntPtr notify);
        [PreserveSig] int GetChannelCount(out int count);
        [PreserveSig] int SetMasterVolumeLevel(float db, ref Guid ctx);
        [PreserveSig] int SetMasterVolumeLevelScalar(float level, ref Guid ctx);
        [PreserveSig] int GetMasterVolumeLevel(out float db);
        [PreserveSig] int GetMasterVolumeLevelScalar(out float level);
        [PreserveSig] int SetChannelVolumeLevel(int channel, float db, ref Guid ctx);
        [PreserveSig] int SetChannelVolumeLevelScalar(int channel, float level, ref Guid ctx);
        [PreserveSig] int GetChannelVolumeLevel(int channel, out float db);
        [PreserveSig] int GetChannelVolumeLevelScalar(int channel, out float level);
        [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid ctx);
        [PreserveSig] int GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
    }

    [Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionManager2
    {
        [PreserveSig] int GetAudioSessionControl(IntPtr sessionGuid, int flags, out IntPtr control);
        [PreserveSig] int GetSimpleAudioVolume(IntPtr sessionGuid, int flags, out IntPtr volume);
        [PreserveSig] int GetSessionEnumerator(out IAudioSessionEnumerator sessions);
    }

    [Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionEnumerator
    {
        [PreserveSig] int GetCount(out int count);
        [PreserveSig] int GetSession(int index, out IAudioSessionControl2 session);
    }

    [Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionControl2
    {
        [PreserveSig] int GetState(out int state);
        [PreserveSig] int GetDisplayName([MarshalAs(UnmanagedType.LPWStr)] out string name);
        [PreserveSig] int SetDisplayName([MarshalAs(UnmanagedType.LPWStr)] string name, ref Guid ctx);
        [PreserveSig] int GetIconPath([MarshalAs(UnmanagedType.LPWStr)] out string path);
        [PreserveSig] int SetIconPath([MarshalAs(UnmanagedType.LPWStr)] string path, ref Guid ctx);
        [PreserveSig] int GetGroupingParam(out Guid group);
        [PreserveSig] int SetGroupingParam(ref Guid group, ref Guid ctx);
        [PreserveSig] int RegisterAudioSessionNotification(IntPtr client);
        [PreserveSig] int UnregisterAudioSessionNotification(IntPtr client);
        [PreserveSig] int GetSessionIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetSessionInstanceIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetProcessId(out int pid);
        [PreserveSig] int IsSystemSoundsSession();
        [PreserveSig] int SetDuckingPreference([MarshalAs(UnmanagedType.Bool)] bool optOut);
    }

    [Guid("87CE5498-68D6-44E5-9215-6DA47EF883D8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface ISimpleAudioVolume
    {
        [PreserveSig] int SetMasterVolume(float level, ref Guid ctx);
        [PreserveSig] int GetMasterVolume(out float level);
        [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid ctx);
        [PreserveSig] int GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
    }

    [Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioMeterInformation
    {
        [PreserveSig] int GetPeakValue(out float peak);
    }

    // Not in the Windows SDK, but how every "switch audio device" tool does it.
    [Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicyConfig
    {
        [PreserveSig] int GetMixFormat([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr format);
        [PreserveSig] int GetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string id, int isDefault, IntPtr format);
        [PreserveSig] int ResetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string id);
        [PreserveSig] int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr endpointFormat, IntPtr mixFormat);
        [PreserveSig] int GetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string id, int isDefault, IntPtr defaultPeriod, IntPtr minPeriod);
        [PreserveSig] int SetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr period);
        [PreserveSig] int GetShareMode([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr mode);
        [PreserveSig] int SetShareMode([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr mode);
        [PreserveSig] int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr key, IntPtr value);
        [PreserveSig] int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string id, IntPtr key, IntPtr value);
        [PreserveSig] int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string id, int role);
        [PreserveSig] int SetEndpointVisibility([MarshalAs(UnmanagedType.LPWStr)] string id, int visible);
    }

    [DllImport("ole32.dll")]
    static extern int PropVariantClear(ref PROPVARIANT pv);

    static void Check(int hr, string what)
    {
        if (hr < 0) throw new InvalidOperationException(what + " failed (0x" + hr.ToString("X8") + ")");
    }

    static IMMDeviceEnumerator Enumerator()
    {
        return (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();
    }

    // flow: 0 = playback (render), 1 = recording (capture)
    static IMMDevice DefaultDevice(int flow)
    {
        IMMDevice d;
        int hr = Enumerator().GetDefaultAudioEndpoint(flow, 1, out d);
        if (hr < 0 || d == null) return null;
        return d;
    }

    static string IdOf(IMMDevice d)
    {
        string id;
        Check(d.GetId(out id), "GetId");
        return id;
    }

    static string NameOf(IMMDevice d)
    {
        IPropertyStore store;
        if (d.OpenPropertyStore(0, out store) < 0 || store == null) return IdOf(d);
        PROPERTYKEY key = new PROPERTYKEY();
        key.fmtid = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0");
        key.pid = 14; // PKEY_Device_FriendlyName
        PROPVARIANT v;
        if (store.GetValue(ref key, out v) < 0) return IdOf(d);
        string name = v.vt == 31 && v.p != IntPtr.Zero ? Marshal.PtrToStringUni(v.p) : null;
        PropVariantClear(ref v);
        return string.IsNullOrEmpty(name) ? IdOf(d) : name;
    }

    static T Activate<T>(IMMDevice d) where T : class
    {
        Guid iid = typeof(T).GUID;
        object o;
        Check(d.Activate(ref iid, CLSCTX_ALL, IntPtr.Zero, out o), "Activate " + typeof(T).Name);
        return (T)o;
    }

    // For GlassDeck.Mix.cs: one interface of the device with this id.
    internal static T Open<T>(string id) where T : class
    {
        IMMDevice d;
        Check(Enumerator().GetDevice(id, out d), "GetDevice");
        return Activate<T>(d);
    }

    // ------------------------------------------------------------- devices
    public static List<GlassDeckAudioDevice> Devices(int flow)
    {
        List<GlassDeckAudioDevice> list = new List<GlassDeckAudioDevice>();
        IMMDevice def = DefaultDevice(flow);
        string defId = def != null ? IdOf(def) : null;
        IMMDeviceCollection all;
        if (Enumerator().EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE, out all) < 0 || all == null) return list;
        int n;
        all.GetCount(out n);
        for (int i = 0; i < n; i++)
        {
            IMMDevice d;
            if (all.Item(i, out d) < 0 || d == null) continue;
            GlassDeckAudioDevice x = new GlassDeckAudioDevice();
            x.Id = IdOf(d);
            x.Name = NameOf(d);
            x.IsDefault = x.Id == defId;
            list.Add(x);
        }
        return list;
    }

    // Makes a device the default for everything (games, music and calls).
    public static void SetDefault(string id)
    {
        IMMDevice d;
        Check(Enumerator().GetDevice(id, out d), "GetDevice");
        IPolicyConfig pc = (IPolicyConfig)new PolicyConfigCom();
        for (int role = 0; role < 3; role++) Check(pc.SetDefaultEndpoint(id, role), "SetDefaultEndpoint");
    }

    static IAudioEndpointVolume EndpointVolume(int flow)
    {
        IMMDevice d = DefaultDevice(flow);
        if (d == null) throw new InvalidOperationException(flow == 0 ? "No speakers or headphones." : "No microphone.");
        return Activate<IAudioEndpointVolume>(d);
    }

    public static bool HasDevice(int flow) { return DefaultDevice(flow) != null; }

    public static float GetVolume(int flow)
    {
        float v;
        Check(EndpointVolume(flow).GetMasterVolumeLevelScalar(out v), "GetVolume");
        return v;
    }

    public static void SetVolume(int flow, float level)
    {
        Check(EndpointVolume(flow).SetMasterVolumeLevelScalar(Math.Max(0f, Math.Min(1f, level)), ref NoContext), "SetVolume");
    }

    public static bool GetMute(int flow)
    {
        bool m;
        Check(EndpointVolume(flow).GetMute(out m), "GetMute");
        return m;
    }

    public static void SetMute(int flow, bool mute)
    {
        Check(EndpointVolume(flow).SetMute(mute, ref NoContext), "SetMute");
    }

    // ---------------------------------------------------------------- apps
    static Dictionary<int, string> nameCache = new Dictionary<int, string>();

    static string AppName(int pid, out string key)
    {
        key = "pid" + pid;
        try
        {
            Process p = Process.GetProcessById(pid);
            key = p.ProcessName.ToLowerInvariant();
            string name;
            lock (nameCache) if (nameCache.TryGetValue(pid, out name)) return name;
            name = null;
            try { name = p.MainModule.FileVersionInfo.FileDescription; } catch { }
            if (string.IsNullOrEmpty(name) || name.Length > 40) name = p.ProcessName;
            lock (nameCache) nameCache[pid] = name;
            return name;
        }
        catch { return "App " + pid; }
    }

    internal delegate void SessionVisitor(string key, string name, ISimpleAudioVolume vol, bool active);

    static void EachSession(SessionVisitor visit)
    {
        IMMDevice d = DefaultDevice(0);
        if (d != null) EachSession(d, visit);
    }

    // For GlassDeck.Mix.cs: the apps playing on one output.
    internal static void EachSession(string deviceId, SessionVisitor visit)
    {
        IMMDevice d;
        if (Enumerator().GetDevice(deviceId, out d) >= 0 && d != null) EachSession(d, visit);
    }

    public static string DefaultId(int flow)
    {
        IMMDevice d = DefaultDevice(flow);
        return d == null ? null : IdOf(d);
    }

    // role: 0 = games and system sounds, 1 = music and films, 2 = calls
    public static string DefaultId(int flow, int role)
    {
        IMMDevice d;
        return Enumerator().GetDefaultAudioEndpoint(flow, role, out d) < 0 || d == null ? null : IdOf(d);
    }

    public static void SetDefault(string id, int role)
    {
        Check(((IPolicyConfig)new PolicyConfigCom()).SetDefaultEndpoint(id, role), "SetDefaultEndpoint");
    }

    // How loud an output is right now, its volume and its mute.
    internal static void OutputNow(string deviceId, out float peak, out float volume, out bool muted)
    {
        IAudioEndpointVolume v = Open<IAudioEndpointVolume>(deviceId);
        Check(v.GetMasterVolumeLevelScalar(out volume), "GetVolume");
        Check(v.GetMute(out muted), "GetMute");
        Check(Open<IAudioMeterInformation>(deviceId).GetPeakValue(out peak), "GetPeakValue");
    }

    static void EachSession(IMMDevice d, SessionVisitor visit)
    {
        IAudioSessionManager2 mgr = Activate<IAudioSessionManager2>(d);
        IAudioSessionEnumerator en;
        if (mgr.GetSessionEnumerator(out en) < 0 || en == null) return;
        int n;
        en.GetCount(out n);
        for (int i = 0; i < n; i++)
        {
            IAudioSessionControl2 s;
            if (en.GetSession(i, out s) < 0 || s == null) continue;
            int state;
            s.GetState(out state);
            if (state == 2) continue; // expired
            string key, name;
            if (s.IsSystemSoundsSession() == 0) { key = "system"; name = "System sounds"; }
            else
            {
                int pid;
                s.GetProcessId(out pid);
                if (pid == 0) continue;
                name = AppName(pid, out key);
            }
            visit(key, name, (ISimpleAudioVolume)s, state == 1);
        }
    }

    // One entry per app, even when it has several sessions (browsers do).
    public static List<GlassDeckAudioApp> Apps()
    {
        Dictionary<string, GlassDeckAudioApp> byKey = new Dictionary<string, GlassDeckAudioApp>();
        List<GlassDeckAudioApp> list = new List<GlassDeckAudioApp>();
        EachSession(delegate (string key, string name, ISimpleAudioVolume vol, bool active)
        {
            GlassDeckAudioApp a;
            if (!byKey.TryGetValue(key, out a))
            {
                a = new GlassDeckAudioApp();
                a.Key = key;
                a.Name = name;
                float v; bool m;
                vol.GetMasterVolume(out v);
                vol.GetMute(out m);
                a.Volume = v;
                a.Muted = m;
                byKey[key] = a;
                list.Add(a);
            }
            if (active) a.Active = true;
        });
        return list;
    }

    public static int SetAppVolume(string key, float level)
    {
        int n = 0;
        float l = Math.Max(0f, Math.Min(1f, level));
        EachSession(delegate (string k, string name, ISimpleAudioVolume vol, bool active)
        {
            if (k == key) { vol.SetMasterVolume(l, ref NoContext); n++; }
        });
        return n;
    }

    public static int SetAppMute(string key, bool mute)
    {
        int n = 0;
        EachSession(delegate (string k, string name, ISimpleAudioVolume vol, bool active)
        {
            if (k == key) { vol.SetMute(mute, ref NoContext); n++; }
        });
        return n;
    }

    // ----------------------------------------------------------- soundboard
    [DllImport("winmm.dll", CharSet = CharSet.Unicode)]
    static extern int mciSendString(string command, StringBuilder ret, int retLength, IntPtr callback);

    [DllImport("winmm.dll", CharSet = CharSet.Unicode)]
    static extern bool mciGetErrorString(int error, StringBuilder text, int length);

    // Plays MP3, WAV, WMA and M4A through the default playback device.
    public static string Mci(string command)
    {
        StringBuilder ret = new StringBuilder(512);
        int err = mciSendString(command, ret, ret.Capacity, IntPtr.Zero);
        if (err != 0)
        {
            StringBuilder msg = new StringBuilder(512);
            mciGetErrorString(err, msg, msg.Capacity);
            throw new InvalidOperationException(msg.Length > 0 ? msg.ToString() : "Sound error " + err);
        }
        return ret.ToString();
    }
}
