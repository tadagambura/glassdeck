# Temporary: which form of SwDeviceCreate works on this Windows?
$src = @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class SW {
  [StructLayout(LayoutKind.Sequential)] public struct CI { public int Size; public IntPtr Id, Hw, Compat, Container; public uint Caps; public IntPtr Desc, Loc, Sec; }
  public delegate void CB(IntPtr d, int r, IntPtr c, IntPtr i);
  [DllImport("cfgmgr32.dll", CharSet=CharSet.Unicode, EntryPoint="SwDeviceCreate")] static extern int A(string e, string p, ref CI i, uint n, IntPtr l, CB cb, IntPtr c, out IntPtr h);
  [DllImport("api-ms-win-devices-swdevice-l1-1-0.dll", CharSet=CharSet.Unicode, EntryPoint="SwDeviceCreate")] static extern int B(string e, string p, ref CI i, uint n, IntPtr l, CB cb, IntPtr c, out IntPtr h);
  [DllImport("cfgmgr32.dll", EntryPoint="SwDeviceClose")] static extern void Close(IntPtr h);
  static IntPtr S(string s) { return s == null ? IntPtr.Zero : Marshal.StringToHGlobalUni(s); }
  public static string Try(bool api, string en, string parent, string id, string hw, bool compat, uint caps, int hold) {
    var i = new CI(); i.Size = Marshal.SizeOf(typeof(CI)); i.Id = S(id); i.Hw = hw == null ? IntPtr.Zero : S(hw + "\0"); i.Compat = compat ? i.Hw : IntPtr.Zero; i.Caps = caps; i.Desc = S("GlassDeck probe");
    int res = 1; string inst = ""; var ev = new ManualResetEvent(false);
    CB cb = delegate(IntPtr d, int r, IntPtr c, IntPtr n) { res = r; inst = n == IntPtr.Zero ? "" : Marshal.PtrToStringUni(n); ev.Set(); };
    IntPtr h; int hr;
    try { hr = api ? B(en, parent, ref i, 0, IntPtr.Zero, cb, IntPtr.Zero, out h) : A(en, parent, ref i, 0, IntPtr.Zero, cb, IntPtr.Zero, out h); } catch (Exception e) { return e.GetType().Name + " " + e.Message; }
    if (hr < 0) return string.Format("returned 0x{0:X8}", hr);
    bool done = ev.WaitOne(15000); Thread.Sleep(hold);
    string s = string.Format("returned 0x{0:X8}, callback {1} 0x{2:X8} {3}", hr, done, res, inst);
    if (hold > 0) { s += " | " + string.Join(" ; ", new string[0]); }
    Close(h); GC.KeepAlive(cb); return s; }
}
'@
Add-Type -TypeDefinition $src
"build $([Environment]::OSVersion.Version) 64-bit process: $([Environment]::Is64BitProcess)"
foreach ($f in 'System32\drivers\IndirectKmd.sys', 'System32\drivers\UMDF\IddCx.dll', 'System32\drivers\UMDF\IddCx0102.dll', 'System32\IddCx.dll', 'System32\drivers\WUDFRd.sys', 'System32\WUDFHost.exe', 'System32\swdevice.dll', 'System32\devobj.dll', 'System32\drivers\swenum.sys') { "$f : $(Test-Path "$env:windir\$f")" }
Get-ChildItem "$env:windir\System32" -Recurse -Filter 'IddCx*' -ErrorAction SilentlyContinue | ForEach-Object FullName
Get-Service DeviceInstall, DsmSvc, PlugPlay, DeviceAssociationService -ErrorAction SilentlyContinue | Format-Table Name, Status, StartType | Out-String
$root = 'HTREE\ROOT\0'
"cfgmgr32, as the helper does:  " + [SW]::Try($false, 'GlassDeck', $root, 'ExtraDisplay', 'MttVDD', $true, 11, 0)
"api set:                       " + [SW]::Try($true, 'GlassDeck', $root, 'ExtraDisplay', 'MttVDD', $true, 11, 0)
"no driver required:            " + [SW]::Try($false, 'GlassDeck', $root, 'ExtraDisplay2', 'MttVDD', $true, 3, 0)
"no hardware id, no caps:       " + [SW]::Try($false, 'GlassDeck', $root, 'Plain', $null, $false, 0, 0)
"id and names of the MS sample: " + [SW]::Try($false, 'MttVDD', $root, 'MttVDD', 'MttVDD', $true, 11, 0)
Get-PnpDevice | Where-Object { $_.InstanceId -match 'GLASSDECK|MTTVDD' } | Format-Table Status, Problem, Class, InstanceId | Out-String
Get-Content C:\Windows\INF\setupapi.dev.log | Select-String '^>>>|^<<<|^!' | Select-Object -Last 20
'--- Microsoft devgen'
$kits = "${env:ProgramFiles(x86)}\Windows Kits\10"
$devgen = Get-ChildItem $kits -Recurse -Filter devgen.exe -ErrorAction SilentlyContinue | Where-Object FullName -match 'x64' | Select-Object -Last 1
if ($devgen) {
    & $devgen.FullName /? 2>&1 | Select-Object -First 30 | Out-String
    & $devgen.FullName /add /bus SWD /instanceid gdprobe /hardwareid GdProbe 2>&1 | Out-String
    & $devgen.FullName /add /instanceid gdprobe2 /hardwareid GdProbe 2>&1 | Out-String
} else { 'no devgen on this image' }
'--- loader trace'
$cdb = Get-ChildItem "$kits\Debuggers\x64\cdb.exe" -ErrorAction SilentlyContinue
$exe = "$env:RUNNER_TEMP\swprobe.exe"
Add-Type -TypeDefinition ($src + "`npublic static class P { public static void Main() { System.Console.WriteLine(SW.Try(false, `"GlassDeck`", `"HTREE\\ROOT\\0`", `"Trace`", null, false, 0, 0)); } }") -OutputAssembly $exe -OutputType ConsoleApplication
& $exe
if ($cdb) {
    $gflags = "$kits\Debuggers\x64\gflags.exe"
    & $gflags /i swprobe.exe +sls | Out-Null
    $t = & $cdb.FullName -g -G $exe 2>&1
    "trace lines: $(@($t).Count)"
    $t | Select-String -Pattern 'ERROR|not found|c0000135|LdrLoadDll - ENTER' | Select-Object -Last 45 | ForEach-Object { $_.Line.Substring(0, [math]::Min(200, $_.Line.Length)) }
} else { 'no cdb on this image' }
'--- the software device enumerator'
Get-PnpDevice | Where-Object InstanceId -like 'SWD\*' | Select-Object -First 8 | Format-Table Status, Class, InstanceId | Out-String
Get-ChildItem HKLM:\SYSTEM\CurrentControlSet\Enum\SWD -ErrorAction SilentlyContinue | ForEach-Object Name
exit 0
