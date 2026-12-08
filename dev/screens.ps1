# Prints one line per monitor on the desktop, for dev/display-driver-check.mjs.
$pc = Join-Path (Split-Path $PSScriptRoot -Parent) 'pc'
Add-Type -Path "$pc\GlassDeck.Native.cs" -ReferencedAssemblies System.Drawing -IgnoreWarnings
Add-Type -Path "$pc\GlassDeck.Display.cs", "$pc\GlassDeck.DisplayInput.cs", "$pc\GlassDeck.VirtualMonitor.cs" -ReferencedAssemblies System.Core, System.Runtime.Serialization, System.Xml -IgnoreWarnings
[GlassDeckNative]::MakeDpiAware()
[GlassDeckScreens]::Describe()
