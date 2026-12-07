# A full-screen window that writes down the input Windows gives it, one line per
# event. dev/display-input-check.mjs compares that with what the tablet sent.
param([string]$Log)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public class InputWindow : Form
{
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point p);
    readonly StreamWriter log;
    Point last = new Point(-1, -1);
    public static void Aware() { SetProcessDpiAwarenessContext(new IntPtr(-4)); }
    public InputWindow(string path)
    {
        log = new StreamWriter(new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.ReadWrite));
        log.AutoFlush = true;
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        Bounds = Screen.PrimaryScreen.Bounds;
        TopMost = true;
        var t = new Timer { Interval = 15 };
        t.Tick += delegate { Point p; if (GetCursorPos(out p) && p != last) { last = p; log.WriteLine("cursor " + p.X + " " + p.Y); } };
        t.Start();
        Shown += delegate { log.WriteLine("ready " + Width + " " + Height); };
    }
    static int Low(IntPtr v) { return (short)(v.ToInt64() & 0xffff); }
    static int High(IntPtr v) { return (short)(v.ToInt64() >> 16 & 0xffff); }
    protected override void WndProc(ref Message m)
    {
        switch (m.Msg)
        {
            case 0x201: case 0x203: log.WriteLine("left down"); break;   // 0x203: the second press of a double click
            case 0x202: log.WriteLine("left up"); break;
            case 0x204: log.WriteLine("right down"); break;
            case 0x205: log.WriteLine("right up"); return;
            case 0x20A: log.WriteLine("wheel " + High(m.WParam)); break;
            case 0x20E: log.WriteLine("hwheel " + High(m.WParam)); break;
            case 0x100: case 0x104: log.WriteLine("key down " + (m.LParam.ToInt64() >> 16 & 0x1ff)); return;
            case 0x101: case 0x105: log.WriteLine("key up " + (m.LParam.ToInt64() >> 16 & 0x1ff)); return;
            case 0x246: log.WriteLine("touch down " + Low(m.WParam) + " " + Low(m.LParam) + " " + High(m.LParam)); return;
            case 0x245: if ((m.WParam.ToInt64() >> 16 & 4) != 0) log.WriteLine("touch move " + Low(m.WParam) + " " + Low(m.LParam) + " " + High(m.LParam)); return;
            case 0x247: log.WriteLine("touch up " + Low(m.WParam)); return;
            case 0x24C: log.WriteLine("touch lost " + Low(m.WParam)); return;
        }
        base.WndProc(ref m);
    }
}
'@
[InputWindow]::Aware()
[System.Windows.Forms.Application]::Run((New-Object InputWindow $Log))
