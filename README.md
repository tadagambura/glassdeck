# GlassDeck

Turn an Android tablet into a liquid-glass control centre for a Windows PC.
Every button runs on the **PC**; the tablet is the remote.

| Page | What's on it |
|---|---|
| **Media** | One tap opens Spotify, Netflix, Crunchyroll, Discord, Steam… on the PC |
| **Control Centre** | Live CPU / GPU temperature and load, fans, fan mode, RGB colour, sound, power, and **SYS HEALTH** (a Task Manager: performance, disks, network, processes with End task) |
| **My Apps** | Any app installed on the PC. Tap an empty slot to add one |
| **Displays** | His monitors as Windows arranges them, with every open window. Drag a window to snap it |

**Long-press any app** for: Open on PC · Open on this tablet · Open on display… · Move to display… · Restart · Close · Force quit · Rename · Change app · Remove · Uninstall…

**Displays page:** drag a window onto a screen.
Top edge → full screen · left/right edge → half · corners → quarter · on a portrait screen, upper/lower part → top/bottom half · middle → just move it. Long-press a window for the same options as a menu, plus Minimise and Close.

Everything can be renamed: long-press a button, or a page's tab in the top bar.

**Look:** "Aether" liquid glass: charcoal glass panels, Discord-blurple accents, a floating command bar (pages, live CPU/GPU temperature, the PC's online status) and a hint bar with free disk space and uptime. The older colourful wallpapers are still in Settings.

---

## Connecting the tablet to the PC

You need: the PC and the tablet on the **same Wi-Fi / home network**.

### 1. On the PC (once, about 5 minutes)

1. **Download GlassDeck**: on the [repo page](https://github.com/tadagambura/glassdeck) click **Code → Download ZIP**.
   Unzip it somewhere it can stay, e.g. `C:\GlassDeck`.
2. **Temperatures and fans** (recommended): install
   [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases) and open it.
   - *Options → Remote Web Server → Run* (leave the port at **8085**)
   - *Options → Run On Windows Startup*, *Start Minimized*, *Minimize To Tray*

   Without it everything else still works; the temperature and fan tiles just say so.
3. Open the `pc` folder and **double-click `install.cmd`**. Say **Yes** to the admin prompt.
   It opens port 8787 to the home network only, makes GlassDeck start at every log-on, and shows:
   ```
   GlassDeck is set up.
   On the tablet, tap Find my PC, or type: 192.168.1.23
   PIN: 482915
   ```
   Keep that window open for the next step. (The PIN is also in `pc\config.json`.)

### 2. On the tablet

1. Install `GlassDeck.apk` (from the latest
   [CI run](https://github.com/tadagambura/glassdeck/actions) → *Artifacts → GlassDeck-apk*, or built with `android/build.sh`).
2. Open **GlassDeck** → **Find my PC** → tap the PC → type the **PIN** → **Connect**.
   *Name on the tablet* sets what the tablet calls the PC.
3. The pill top-right turns green with the PC's name. Done.

### Optional extras

| For | Do this |
|---|---|
| **Fan mode** buttons | Install [FanControl](https://getfancontrol.com) and save three configs named `Quiet.json`, `Balanced.json`, `Turbo.json`. Paths are in `pc\config.json` → `controls.fanProfiles`. |
| **Lighting** colours | Install [OpenRGB](https://openrgb.org), turn on *SDK Server* (port 6742). Path is in `controls.rgb`. |
| **Wake PC** from the tablet | Turn on *Wake on LAN* in the BIOS and in the network adapter's settings (*Power Management → Allow this device to wake the computer*). The tablet shows **Wake PC** when the PC is off. |
| Keep the tablet on | It stays awake while GlassDeck is open and dims to a clock after 5 minutes idle (Settings → *Dim to a clock after*). |

### If it won't connect

- **"Can't reach the PC"**: is GlassDeck running? Task Scheduler should show a *GlassDeck* task; or double-click `pc\start.cmd` to run it in a window and see errors.
- **Find my PC finds nothing**: type the PC's address by hand (shown by `install.cmd`, or run `ipconfig` and use the *IPv4 Address*).
- **Wrong PIN**: use the PIN in `pc\config.json`. Delete the `pin` value and restart GlassDeck to get a new one.
- **Different network**: the PC's firewall rule only allows devices on the same local network.
- **Uninstall**: right-click `pc\uninstall.ps1` → *Run with PowerShell*.

---

## How it works

- `pc/GlassDeck.ps1`: a small web server in Windows PowerShell 5.1 (already on every Windows 10/11). Nothing to install.
  It only runs what the tablet's buttons stand for. New buttons can only be apps that are really installed, never arbitrary commands, and every request needs the PIN (8 wrong tries locks that device out for a minute).
- `pc/GlassDeck.Native.cs`: Win32 helpers compiled on start-up (media keys, window snapping, app icons).
- `ui/`: the tablet UI (plain HTML/CSS/JS), bundled into the app.
- `android/`: a 70 KB full-screen app that hosts the UI, keeps the screen on, and adds haptics, Wake-on-LAN and *open on this tablet*. Builds with just the Android SDK: `android/build.sh`.
- `dev/mock-server.mjs`: a pretend PC for working on the UI: `node dev/mock-server.mjs`, then `adb reverse tcp:8787 tcp:8787` and connect to `127.0.0.1`, PIN `123456`.

CI runs the server on a real Windows machine and tests every endpoint (including snapping a window and End task), and builds the APK.

Brand icons from [Simple Icons](https://simpleicons.org) (CC0). Fonts: Wix Madefor Display, Instrument Sans and Source Code Pro, under the SIL Open Font License (`ui/fonts/OFL-*.txt`).
