# The downloads of the two helpers, OpenRGB and LibreHardwareMonitor. They run
# with admin rights at every log-on, so only these exact files are used: fixed
# versions from the projects' own releases. install.ps1 downloads one only if
# the helper isn't there yet.

$HelperFiles = @{
    OpenRGB = @{            # 1.1
        url    = 'https://github.com/CalcProgrammer1/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.msi'
        sha256 = 'a4ce48a5e1532750ad4f5248424d42f7f2c710775cee88db070ccdb63c549caa'
    }
    LibreHardwareMonitor = @{   # 0.9.6
        url    = 'https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/download/v0.9.6/LibreHardwareMonitor.zip'
        sha256 = '086d9f1b5a99e643edc2cfaaac16051685b551e4c5ac0b32a57c58c0e529c001'
    }
}

# A new folder only administrators can change, so nobody can swap a file
# between the check and its use. Whoever asked for it deletes it.
function New-HelperFolder {
    $dir = Join-Path $env:SystemRoot "Temp\GlassDeck-$([guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory $dir | Out-Null
    & icacls.exe $dir /inheritance:r /grant '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' | Out-Null
    if ($LASTEXITCODE) { Remove-Item -LiteralPath $dir -Force -ErrorAction SilentlyContinue; throw "couldn't protect the download folder" }
    $dir
}

function Get-HelperFile([string]$which, [string]$to) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $f = $HelperFiles[$which]
    Invoke-WebRequest -Uri $f.url -OutFile $to -UseBasicParsing
    if ((Get-FileHash -LiteralPath $to -Algorithm SHA256).Hash -ne $f.sha256) {
        Remove-Item -LiteralPath $to -Force
        throw "The download of $which isn't the file we expected, so it wasn't used."
    }
}
