# GlassDeck

Turn a tablet or a touchscreen laptop into a control centre for a PC, Windows or Linux.
Every button runs on the **PC**; the tablet is the remote.

## Two setups in this repository

One repository, two setups that share the pages and the tests:

- **Tao's setup (Windows PC + Android tablet).** The PC runs the PowerShell server in `pc/` (HTTP on port 8787 with a PIN, Extra Display's stream on 8789), installed with `pc\install.cmd` from the ZIP. The tablet runs the Android app in `android/`. The rest of this README is about this setup; updating it is in [docs/TAO-UPDATE.md](docs/TAO-UPDATE.md).
- **Tada's setup (Rust agent + deck app).** The agent `glassdeck` (crate `glassdeckd`, in `agent/`) runs on Linux on Archie, with the GNOME window extension in `gnome/`, and also on Windows on the EliteBook. The deck app in `deck/` (Tauri, on the EliteBook) talks to agents over mutual TLS on port 8788, after pairing. See [docs/LINUX-AGENT.md](docs/LINUX-AGENT.md) and [docs/DECK.md](docs/DECK.md).
- **Shared by both:** `ui/` (the pages: bundled into the Android app and used as the deck app's front end; the agent doesn't serve them), `protocol/`, the tests in `dev/` and CI in `.github/workflows/`. A change there reaches both setups. `pc/` doesn't start or need the Rust agent.

| Docs for | |
|---|---|
| Tao's setup | [TAO-UPDATE](docs/TAO-UPDATE.md), [SOUND-FIRST-RUN](docs/SOUND-FIRST-RUN.md), [LIGHTS-FIRST-RUN](docs/LIGHTS-FIRST-RUN.md), [EXTRA-DISPLAY-FIRST-RUN](docs/EXTRA-DISPLAY-FIRST-RUN.md) |
| Tada's setup | [LINUX-AGENT](docs/LINUX-AGENT.md), [DECK](docs/DECK.md), [CYBER](docs/CYBER.md), [HUB](docs/HUB.md), [REGISTRY](docs/REGISTRY.md) |
| Both | [PROTOCOL](docs/PROTOCOL.md), [ARCHITECTURE](docs/ARCHITECTURE.md), [DISPLAY](docs/DISPLAY.md), [ROADMAP](docs/ROADMAP.md), [AUDIT](docs/AUDIT.md) |

---

## Tao's setup: the tablet and the Windows PC

| Page | What's on it |
|---|---|
| **Media** | One tap opens Spotify, Netflix, Crunchyroll, Discord, Steam… on the PC |
| **Home** | A dashboard: processor and video card temperature rings with load, RAM, storage, a live network graph, **fans** (Auto / Quiet / Balanced / Turbo), the **AIO** (pump speed, coolant temperature, pump mode), **lighting** (colour wheel or hex code, for fans, RAM, board and GPU), sound, power, and **SYS HEALTH** (a Task Manager: performance, disks, network, processes with End task) |
| **My Apps** | Any app installed on the PC. Tap an empty slot to add one |
| **Displays** | His monitors as Windows arranges them, with every open window. Drag a window to snap it. **Close all** (top right, tap twice) closes every app; any with unsaved work asks on the PC. **Use tablet as a screen** makes the tablet an extra monitor, if Extra Display was installed ([first run](docs/EXTRA-DISPLAY-FIRST-RUN.md)) |
| **Sound** | A **mixer**: speakers, mic and every app's own volume and mute, and which speakers or mic Windows uses. A **soundboard**: pads that play on the PC; **+ Add sounds** opens sound websites in the app, and their Download buttons put the sound straight on the board. **Friends** sends your mic and the soundboard into Discord together, with separate levels for your mic, the soundboard (for friends and for you) and the rest of the PC. It needs [VB-CABLE](https://www.vb-cable.com) by VB-Audio, which is donationware: all participations are welcome |

**Long-press any app** for: Open on PC · Open on this tablet · Open on display… · Move to display… · Restart · Close · Force quit · Rename · Change app · Remove · Uninstall…

**Displays page:** drag a window onto a screen.
Top edge → full screen · left/right edge → half · corners → quarter · on a portrait screen, upper/lower part → top/bottom half · middle → just move it. Long-press a window for the same options as a menu, plus Minimise and Close.

Everything can be renamed: long-press a button, or a page in the sidebar.

**Look:** a dark console. Pages sit in a sidebar (Home, Media, My Apps, Displays, Sound, plus Tools: SYS HEALTH, Processes, Fan curves, Settings) with the PC's status and a Lock PC button at its foot. Home is a dashboard of cards with green "all good" dots, blue temperature rings and a purple network graph. The tablet's own settings (haptics, moving background, dim to a clock, and more) are toggles on Home.

---

## Connecting the tablet to the PC

You need: the PC and the tablet on the **same Wi-Fi / home network**.

### 1. On the PC (once, about 5 minutes)

1. **Download GlassDeck**: on the [repo page](https://github.com/tadagambura/glassdeck) click **Code → Download ZIP**.
   **Extract** it somewhere it can stay (right-click the ZIP → *Extract All…* → `C:\GlassDeck`).
   Running files from inside the ZIP doesn't work.
2. Open the `pc` folder and **double-click `install.cmd`**. Say **Yes** to the admin prompt.
   It opens port 8787 to the home network only, makes GlassDeck start at every log-on, and sets up two free helpers
   that start with Windows and only listen to this PC:
   - [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor): temperatures, fan speeds, fan modes and the AIO pump
   - [OpenRGB](https://openrgb.org): lighting

   Then it shows:
   ```
   GlassDeck is set up.
   On the tablet, tap Find my PC, or type: 192.168.1.23
   PIN: 482915
   ```
   Keep that window open for the next step. (The PIN is also in `pc\config.json`.)

**Updating:** download the new ZIP, extract it into a new folder (not over the old one) and double-click `pc\install.cmd` there.
It finds the GlassDeck you have, wherever that is, and updates it in place. The PIN, layout, fan settings and sounds stay,
and so does the tablet's connection. You can delete the new folder afterwards.
The old version is kept next to it in *GlassDeck <old version> (before update)*, with **Go back to this version** to undo the update.

### 2. On the tablet

1. Install `GlassDeck.apk` (from the latest
   [CI run](https://github.com/tadagambura/glassdeck/actions) → *Artifacts → GlassDeck-apk*, or built with `android/build.sh`).
2. Open **GlassDeck** → **Find my PC** → tap the PC → type the **PIN** → **Connect**.
   *Name on the tablet* sets what the tablet calls the PC.
3. The pill top-right turns green with the PC's name. Done.

**Staying connected.** Pairing gives the tablet the PC's own key, so it knows that PC by more than its address:
- If the PC goes quiet (asleep, restarted), the tablet keeps trying.
- If the router gives the PC a new address, the tablet finds it on the Wi-Fi again by itself and says so.
- Before it sends the PIN anywhere, it asks the machine at that address to prove it's the paired PC. Another PC running GlassDeck on the same network never gets it, and the tablet never switches to it on its own.

To keep the address from changing at all, reserve one for the PC in the router (*DHCP reservation*).

### Optional extras

| For | Do this |
|---|---|
| **AIO pump** | GlassDeck guesses the pump's fan header (named *pump* / *OPT*, or spinning much faster than the fans). If it guesses wrong, tap **Pump** on the AIO card and pick the header. |
| **Wake PC** from the tablet | Turn on *Wake on LAN* in the BIOS and in the network adapter's settings (*Power Management → Allow this device to wake the computer*). The tablet shows **Wake PC** when the PC is off. |
| Keep the tablet on | It stays awake while GlassDeck is open and dims to a clock after 5 minutes idle (Settings → *Dim to a clock after*). |

### Fans, pump and lighting

- **GIGABYTE** (called *BIOS* on other boards; the default) leaves every fan and the pump on the board's own curves: on a GIGABYTE board, the Smart Fan profiles saved in GIGABYTE Control Center or the BIOS. Nothing changes until you pick another mode.
- **Quiet / Balanced / Turbo** are the tablet's own curves. Tap **Curves** on the Fans card (or Tools → Fan curves) to drag the points (copy them from Control Center's Smart Fan graph), rename them, and pick what they follow: CPU, GPU or the hotter of the two. Fans never drop below 20 % (CPU headers 50 % until the pump's header is confirmed, in case the pump is on one), and at 85 °C everything goes to 100 %.
- **With GIGABYTE Control Center:** both can stay installed. Whoever changed the fans last is in charge. If Control Center (or anything else) changes a fan while the tablet is driving it, the tablet hands the fans back and says so, instead of fighting. The fan speeds on the tablet are always live, whoever is in charge.
- **Pump:** Quiet 60 %, Standard 80 %, Max 100 %.
- Stopping GlassDeck hands everything back to the BIOS.
- **Lighting:** the colour goes to everything OpenRGB finds (fans on the board's ARGB headers, RAM, board, graphics card).
- **Effects:** tap **Effects** on the Lighting card for Static, Breathing, Colour cycle, Rainbow or Wave, with brightness and speed, for everything at once or per device and fan header. GlassDeck uses an effect built into the device where there is one and draws it itself where there isn't. Those it draws stop when GlassDeck isn't running. Your choice comes back after a restart, also when OpenRGB starts later. **Save as…** keeps the look of all lights as a profile: tap a profile to switch to it, hold it to replace or delete it.
- **Fan headers:** each ARGB header on the board needs its number of LEDs (the small lights, not the number of fans). At 0 it stays dark, and the Lighting card says so. Tap **Set up** there, or the LED count under **Effects**, to name a header and set its count; **Find it by eye** lights the LEDs one by one so you can see where they end. Step by step: [docs/LIGHTS-FIRST-RUN.md](docs/LIGHTS-FIRST-RUN.md).
- **Some lights don't change?** Double-click `pc\lights-report.cmd`. It writes what OpenRGB can see (devices, headers, LED counts, modes) and what stands out to *GlassDeck lights.txt* on the desktop. It only looks: no light or setting changes.
- To use [FanControl](https://getfancontrol.com) curves instead, give a fan mode in `pc\config.json` → `controls.fanProfiles` an `exe` and `args`.

### Soundboard

- Sounds live in **Music\GlassDeck Sounds** on the PC. Anything dropped in there shows up as a pad.
- **Add sounds** on the tablet: browse [Myinstants](https://www.myinstants.com) or [Pixabay](https://pixabay.com/sound-effects/) inside the app and tap a sound's *Download* button, paste a link to an MP3, or pick a file on the tablet. MP3, WAV, M4A or WMA, up to 8 MB.
- Tap a pad to play it on the PC; tap it again to stop. Hold a pad to rename it, set its volume and colour, move it, or delete it (to the Recycle Bin).
- Sounds play through Windows' default speakers or headset. To let friends in Discord hear them too, say yes to VB-CABLE in `install.cmd`, restart the PC, and turn on **Sound → Friends** on the tablet. Step by step: [docs/SOUND-FIRST-RUN.md](docs/SOUND-FIRST-RUN.md).
- **With [VoiceMeeter](https://vb-audio.com/Voicemeeter/):** GlassDeck doesn't need it and never changes it. While it runs, it normally keeps the headset for itself; GlassDeck then says so and tries again every second, and friends still hear the sounds. *Same as Windows* never picks a VoiceMeeter device, so choose your own mic and headset under Friends. PC audio doesn't change apps that play into VoiceMeeter.

### If it won't connect

- **"Can't reach the PC"**: is GlassDeck running? Task Scheduler should show a *GlassDeck* task. If not, run `install.cmd` again.
  `pc\start.cmd` runs GlassDeck in a window to see errors, but only while that window stays open.
- **Find my PC finds nothing**: type the PC's address by hand (shown by `install.cmd`, or run `ipconfig` and use the *IPv4 Address*).
- **Wrong PIN**: use the PIN in `pc\config.json`. Delete the `pin` value and restart GlassDeck to get a new one.
- **Different network**: the PC's firewall rule only allows devices on the same local network.
- **Uninstall**: right-click `pc\uninstall.ps1` → *Run with PowerShell*. Fans go back to the BIOS; OpenRGB stays installed.

---

## How it works

- `pc/GlassDeck.ps1`: a small web server in Windows PowerShell 5.1 (already on every Windows 10/11). Nothing to install.
  It only runs what the tablet's buttons stand for. New buttons can only be apps that are really installed, never arbitrary commands, and every request needs the PIN (8 wrong tries locks that device out for a minute).
- `pc/GlassDeck.Native.cs`: Win32 helpers compiled on start-up (media keys, window snapping, app icons).
- `ui/`: the tablet UI (plain HTML/CSS/JS), bundled into the app.
- `android/`: a 70 KB full-screen app that hosts the UI, keeps the screen on, and adds haptics, Wake-on-LAN and *open on this tablet*. Builds with just the Android SDK: `android/build.sh`.
- `dev/mock-server.mjs`: a pretend PC for working on the UI: `node dev/mock-server.mjs`, then `adb reverse tcp:8787 tcp:8787` and connect to `127.0.0.1`, PIN `123456`.

CI runs the server on a real Windows machine and tests every endpoint (including snapping a window and End task), and builds the APK.

Pairing words come from the [EFF short wordlist](https://www.eff.org/dice) (CC BY 3.0). Brand icons from [Simple Icons](https://simpleicons.org) (CC0). Fonts: Wix Madefor Display, Instrument Sans and Source Code Pro, under the SIL Open Font License (`ui/fonts/OFL-*.txt`).

Design and status: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (the cross-platform design), [docs/ROADMAP.md](docs/ROADMAP.md) (what's done and what's open) and [docs/AUDIT.md](docs/AUDIT.md) (the first audit, with what has been fixed since).
