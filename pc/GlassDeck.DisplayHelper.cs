// The one part of Extra Display that needs admin rights: it adds the virtual
// monitor, and takes it away again. install.display.ps1 compiles it into
// Program Files, where programs without admin rights can't change it, and
// registers the task "GlassDeck Display" that starts it.
//
// It connects to the GlassDeck server's pipe, reads one line, "width height
// rate", and nothing else. The monitor lives as long as this process holds it:
// when the pipe closes (the display stopped, or the server died) it goes, and
// when this process is killed Windows removes it.
using System;
using System.IO;
using System.IO.Pipes;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using System.Threading;

[assembly: AssemblyTitle("GlassDeck Extra Display")]

static class GlassDeckDisplayHelper
{
    [StructLayout(LayoutKind.Sequential)]
    struct CreateInfo
    {
        public int Size;
        public IntPtr InstanceId, HardwareIds, CompatibleIds, ContainerId;
        public uint Capabilities;
        public IntPtr Description, Location, Security;
    }

    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int SwDeviceCreate(string enumerator, string parent, ref CreateInfo info, uint properties, IntPtr list, IntPtr done, IntPtr context, out IntPtr device);
    [DllImport("cfgmgr32.dll")]
    static extern void SwDeviceClose(IntPtr device);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Locate_DevNodeW(out uint node, string id, uint flags);
    [DllImport("cfgmgr32.dll")]
    static extern int CM_Get_DevNode_Status(out uint status, out uint problem, uint node, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr GetModuleHandleW(string name);
    [DllImport("kernel32.dll", CharSet = CharSet.Ansi)]
    static extern IntPtr GetProcAddress(IntPtr module, string name);

    static int Main()
    {
        bool mine = false;
        // one monitor: wait for the last one to be gone
        using (var one = new Mutex(false, "Global\\GlassDeck.Display.Helper"))
        // Anonymous: whoever owns the pipe can't borrow this process's admin rights
        using (var pipe = new NamedPipeClientStream(".", "GlassDeck.Display", PipeDirection.InOut, PipeOptions.None, TokenImpersonationLevel.Anonymous))
        {
            try
            {
                pipe.Connect(10000);
                try { mine = one.WaitOne(10000); } catch (AbandonedMutexException) { mine = true; }
                if (!mine) { Say(pipe, "The last extra display is still closing."); return 1; }
                int w, h, rate;
                if (!ReadSize(pipe, out w, out h, out rate)) { Say(pipe, "The size isn't valid."); return 1; }
                WriteSettings(w, h, rate);
                return Hold(pipe);
            }
            catch (TimeoutException) { return 1; }
            catch (IOException) { return 1; }
            finally { if (mine) one.ReleaseMutex(); }
        }
    }

    static void Say(Stream pipe, string text)
    {
        var b = Encoding.UTF8.GetBytes(text + "\n");
        pipe.Write(b, 0, b.Length);
        pipe.Flush();
    }

    static bool ReadSize(Stream pipe, out int w, out int h, out int rate)
    {
        w = h = rate = 0;
        var s = new StringBuilder();
        int c;
        while ((c = pipe.ReadByte()) != '\n')
        {
            if (c < 0 || s.Length >= 20 || !(c == ' ' || c >= '0' && c <= '9')) return false;
            s.Append((char)c);
        }
        var p = s.ToString().Split(' ');
        return p.Length == 3 && int.TryParse(p[0], out w) && int.TryParse(p[1], out h) && int.TryParse(p[2], out rate)
            && w >= 640 && w <= 3840 && h >= 480 && h <= 2160 && rate >= 15 && rate <= 60;
    }

    // The driver reads this when the monitor is added. HKLM\SOFTWARE\MikeTheTech\
    // VirtualDisplayDriver\VDDPATH points it to this folder.
    static void WriteSettings(int w, int h, int rate)
    {
        string dir = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        File.WriteAllText(Path.Combine(dir, "vdd_settings.xml"), string.Format(
            "<?xml version='1.0' encoding='utf-8'?>\r\n<vdd_settings>\r\n"
            + "<monitors><count>1</count></monitors>\r\n<gpu><friendlyname>default</friendlyname></gpu>\r\n"
            + "<resolutions><resolution><width>{0}</width><height>{1}</height><refresh_rate>{2}</refresh_rate></resolution></resolutions>\r\n"
            + "<options><CustomEdid>false</CustomEdid><PreventSpoof>false</PreventSpoof><EdidCeaOverride>false</EdidCeaOverride>"
            + "<HardwareCursor>true</HardwareCursor><SDR10bit>false</SDR10bit><HDRPlus>false</HDRPlus>"
            + "<logging>false</logging><debuglogging>false</debuglogging></options>\r\n</vdd_settings>\r\n", w, h, rate), new UTF8Encoding(false));
    }

    static int Hold(Stream pipe)
    {
        IntPtr ids = Marshal.StringToHGlobalUni("MttVDD\0");     // a list: ends with two zeros
        IntPtr id = Marshal.StringToHGlobalUni("ExtraDisplay");
        IntPtr name = Marshal.StringToHGlobalUni("GlassDeck Extra Display");
        var info = new CreateInfo { InstanceId = id, HardwareIds = ids, CompatibleIds = ids, Description = name };
        info.Size = Marshal.SizeOf(typeof(CreateInfo));
        info.Capabilities = 1 | 2 | 8;                            // removable, silent install, needs a driver
        // Windows insists on a callback inside a loaded DLL ("module not found"
        // otherwise), and C# code isn't in one. So it gets a function that does
        // nothing with its arguments (fine on x64, the only kind we install on),
        // and WaitStarted looks at the device itself.
        IntPtr nothing = GetProcAddress(GetModuleHandleW("kernel32.dll"), "GetCurrentProcessId");
        IntPtr device;
        int hr = SwDeviceCreate("GlassDeck", "HTREE\\ROOT\\0", ref info, 0, IntPtr.Zero, nothing, IntPtr.Zero, out device);
        if (hr < 0) { Say(pipe, string.Format("Windows didn't add the display (0x{0:X8}).", hr)); return 1; }
        try
        {
            string error = WaitStarted();
            Say(pipe, error ?? "ok");
            if (error != null) return 1;
            while (pipe.ReadByte() >= 0) { }                      // until the server lets go
            return 0;
        }
        finally { SwDeviceClose(device); }
    }

    // null once the driver runs; the first time, Windows installs it for the device
    static string WaitStarted()
    {
        uint node, status, problem = 0;
        bool seen = false;
        for (int i = 0; i < 100; i++)
        {
            if (CM_Locate_DevNodeW(out node, "SWD\\GlassDeck\\ExtraDisplay", 0) == 0 && CM_Get_DevNode_Status(out status, out problem, node, 0) == 0)
            {
                seen = true;
                if ((status & 0x8) != 0 && (status & 0x400) == 0) return null;   // started, no problem
            }
            Thread.Sleep(250);
        }
        return seen ? string.Format("The display driver didn't start (code {0}).", problem) : "Windows took too long to add the display.";
    }
}
