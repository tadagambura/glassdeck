# Extra Display and the Displays page

The deck becomes a real extra monitor for the PC. GNOME arranges windows onto it like any screen, and touching it moves the pointer there.

**Status:** built. Linux/GNOME agent and EliteBook deck: §1-§10, in daily use on Archie. Tao's Windows PC server and Android tablet: §11-§12. **Before closing Extra Display or restarting anything, read §9's rules.**

**Spike X1 (2026-12-03, the i7, GNOME 50.1 on Wayland)** chose the approach: Mutter's own `org.gnome.Mutter.ScreenCast` (v4) on the session bus, `CreateSession` → `Session.RecordVirtual({cursor-mode})` → `Start`, gives a virtual monitor with **no dialog** (the portal's VIRTUAL source would ask every time). The monitor appears when a consumer negotiates the stream, sized by the width and height the consumer asks for, and disappears when the session stops or the agent's D-Bus connection goes away. Asking for a fixed framerate in the caps fails negotiation, so only width and height are requested. Frames are damage-driven. The spike's own write-up and script were removed once this was built.

## 1. Capability and methods (module `display`)

| | |
|---|---|
| Capability | `display.virtual`. **available** on GNOME with `org.gnome.Mutter.ScreenCast` ≥ 4 and an H.264 encoder; otherwise **unsupported**, with a plain note ("Extra Display needs GNOME on Wayland" / "…needs a video encoder") |
| Scope | `display.extend`, *not* granted by default. Adding a monitor changes the owner's desktop |
| Risk | `consequential`: audited |

| Method | Params | Result |
|---|---|---|
| `display.start` | `{width, height, scale?, max_fps?, codecs?}`. Size in physical pixels, 640–3840 × 480–2160. `scale` is the deck's devicePixelRatio, used for the monitor's GNOME scale. `max_fps` defaults to 60. `codecs` lists what the deck can decode in hardware (from `VideoDecoder.isConfigSupported`), best first, e.g. `["avc1.640033"]`; the host picks the first it can encode. v1 encodes H.264 only | `{id, stream: {path, expires_s}, width, height, codec}`. `codec` is the WebCodecs string derived from the actual SPS (profile, constraints, level), e.g. `avc1.64002A` for 1080p60 |
| `display.stop` | `{id}` | `{}` |
| `display.list` | `{}` | `{displays: [{id, width, height, since}]}` |

At most one virtual display per deck, and two per PC. Ending the session (a disconnect, revocation or the agent stopping) removes the deck's display at once. Mutter also removes it if the agent dies.

## 2. The stream channel

`display.start` returns `stream.path` = `/v1/stream/<token>`: single-use, bound to the device, 60 s to connect, like blob tokens (PROTOCOL §2 Bulk). The deck opens

`wss://host:8788/v1/stream/<token>`, subprotocol `glassdeck.stream.v1`, on its own mutual-TLS connection so that video never queues behind JSON-RPC.

**Host → deck: binary messages**, each 1 type byte, then a payload:

| Type | Payload | Meaning |
|---|---|---|
| `0x01` config | JSON `{codec, width, height}` | (Re)configure the decoder. Sent first, and again whenever the size or codec changes |
| `0x02` key | 8-byte big-endian timestamp µs + H.264 access unit (Annex-B) | Key frame (IDR). **Always carries SPS and PPS in-band** |
| `0x03` delta | as above | Delta frame |
| `0x04` cursor | JSON `{x, y, visible, shape?}`; `shape` = `{png (base64), hx, hy}`, only when the shape changes | Pointer position and shape, drawn by the deck, so moving the pointer costs no video |
| `0x05` bye | JSON `{reason}` | Sent just before the host closes (display stopped on the PC, device revoked, encoder failed), so the deck can say why |

The bitstream is **Annex-B only**: no avcC `description`. Every key frame repeats SPS and PPS (with ffmpeg: `-bsf:v dump_extra -forced-idr 1`), so a decoder can start or restart at any key frame.

**Deck → host: text messages** (JSON, one per message):

| `t` | Fields | Effect |
|---|---|---|
| `pointer` | `x, y` (0..1 of the display), `buttons` (bitmask) | Absolute pointer motion and buttons on the virtual monitor |
| `move` | `dx, dy` (fractions of the display's size), `buttons` | Relative motion of the PC's real pointer (trackpad mode), so it runs on past the display's edge onto the other screens. Sent only when `display.start` returned `relative_pointer: true` |
| `wheel` | `dx, dy` (pixels) | Scroll |
| `touch` | `id, phase` (`down`, `move`, `up`, `cancel`), `x, y` | Touch, through RemoteDesktop's touch API, so GNOME gestures work |
| `key` | `code` (evdev keycode), `down` | Key events for an on-screen keyboard |
| `keyframe` | | Ask for a key frame (decoder reset or after loss) |
| `stats` | `decoded, dropped, backlog, travel_ms` | Every 2 s, for the rate controller. `travel_ms`: how much the frames' travel time varied, from the send time in each frame |

Input goes through `org.gnome.Mutter.RemoteDesktop` sessions attached to the same ScreenCast session (`NotifyPointerMotionAbsolute` on the virtual stream, `NotifyTouchDown/Motion/Up`, `NotifyKeyboardKeycode`). No dialog.

**Flow control:** the host keeps at most 2 unsent frames per stream. When the socket is slower than the encoder, it drops deltas, sends the next frame as a key frame and lowers the bitrate. Frames are damage-driven, so an idle display costs almost nothing.

## 3. Host pipeline

```
Mutter RecordVirtual ──PipeWire (BGRA, damage)──▶ encoder ──Annex-B H.264──▶ stream socket
          ▲                                                                   │
          └──────────── Mutter RemoteDesktop ◀── input JSON ─────────────────┘
```

Encoder choice, best first, chosen at probe time:

1. **GStreamer `nvh264enc`** (NVENC on the RTX 3060): needs `gstreamer1.0-plugins-bad`, which isn't installed on the i7. One `sudo apt install` by Tada gives the simplest and lowest-latency pipeline, all in one process: `pipewiresrc ! cudaupload ! nvh264enc ! appsink`.
2. **ffmpeg `h264_nvenc`** (installed): `pipewiresrc ! videoconvert ! fdsink` raw into `ffmpeg -f rawvideo … -c:v h264_nvenc -tune ull -f h264 -`. It works today. It costs an extra raw-frame copy through a pipe; that's fine at 1080p, tight at 4K60.
3. **Software** (`openh264` or `x264` if present) at reduced size and fps, reported as **degraded**.

Encoder settings: low-latency preset, no B-frames, CBR with a cap starting at 8 Mb/s for 1080p, a key frame every 2 s and on request. Processes run in the agent's cgroup and are killed with the session.

## 4. Deck side

The deck (Tauri WebView2 on the EliteBook) decodes with **WebCodecs `VideoDecoder`** (hardware H.264 on Windows) and draws to a full-screen canvas. Touch, pen and mouse events are normalised to 0..1 and sent as `pointer`/`touch`. A circled X in the corner ends it when held for 1 s, and so does holding Esc for 2 s (DECK.md §3). If decoding fails, the deck asks for a `keyframe` and reconfigures. After 3 failures it stops and says why.

## 5. First measurement (v1, 2026-12-03)

Measured on the i7 end to end (`glassdeck` agent → CLI deck): `display.start 1920x1200` creates a real monitor. The deck gets `0x01 {codec: "avc1.640033"}` (read from the real SPS) and a decodable High@5.1 key frame. Stopping or hanging up removes the monitor and its processes.

**Known limitation:** Mutter sends a frame only when the monitor's *content* changes. Pointer motion alone produces no frame, whether the cursor is embedded or sent as metadata (measured: 90 pointer moves gave 1 frame). GStreamer's `pipewiresrc` drops the cursor-metadata-only buffers. So in v1 the deck saw windows and their changes, but not the PC's pointer moving over a still screen. §9 has what was found later and how it was fixed (the capture restarting after layout changes, and the window extension's repaint).

## 6. Where the code is

- `agent/crates/gd-net`: `/v1/stream/<token>` routing, sharing the blob token table.
- `agent/crates/gd-mod-display`: Mutter ScreenCast and RemoteDesktop (`mutter.rs`), the encoder (`encoder.rs`, `h264.rs`), adaptive bitrate (`abr.rs`), input (`input.rs`), monitors, layout trials and saved layouts (`layout.rs`, `trial.rs`, `profiles.rs`), brightness (`brightness.rs`). `examples/` holds the checks run in a headless GNOME, such as `placing_check.rs`.
- `gnome/glassdeck-windows@glassdeck`: the GNOME Shell extension for windows and the pointer repaint (§9).
- `ui/deck-display.js`, `ui/deck-monitors.js`, `ui/deck-mobile.js`: the deck's Extra display, Monitors and Remote Desktop tabs.
- `pc/GlassDeck.Display*.cs`, `pc/GlassDeck.Display.ps1`, `pc/GlassDeck.VirtualMonitor.cs`: Tao's Windows side (§11). `android/`: Tao's tablet side (§12).

## 7. Measured end to end on the EliteBook (2026-12-04)

i7 (RTX 3060, NVENC via ffmpeg, GNOME Wayland) → deck app on Tada's HP EliteBook (Wi-Fi, WebView2, hardware H.264 decode), real paired device with `display.extend`.

- **Stream:** `display.start` from the deck's Displays → Extra display tab created a 1920×1080 monitor (`Meta-0`) at once. Codec `avc1.64002A` (High@4.2), decoded in hardware.
- **Latency, input → next decoded frame on the deck:** a pointer move sent from the deck, through Mutter, a repaint of a window on the virtual monitor (the cursor), NVENC, Wi-Fi and the decoder. 59 probes: **min 26 ms, median 42 ms, p95 52 ms, max 59 ms**. This round trip includes the deck→PC input leg, so the one-way picture latency is lower. Decode alone: median 0.6 ms, p95 1.8 ms. Frame arrival jitter: median 1.3 ms, p95 6.8 ms. Measured by a hook in the deck page (`DeckDisplay.feed/draw`) driven over the WebView2 debug port.
- **Link going silent mid-drag** (deck page frozen during a title-bar drag with the left button held, so no input or stats reach the PC, as with a dead Wi-Fi link): held input is released after 5 s (heartbeat, PR #63), and the stream ended and **the monitor disappeared 11.5 s** after the freeze (10 s heartbeat plus the 1 s tick). A new display afterwards was empty. **The window had gone back to a real monitor**, and nothing stayed pressed.
- **Deck killed mid-drag** (process ended, TCP reset): the monitor disappeared in **0.9 s**. Held input is released on every stream exit (PR #60).
- **Not yet done:** physically pulling the EliteBook's Wi-Fi. Turning the adapter off remotely needs an admin task on Tada's laptop, which wasn't authorised, so Tada should run that one by hand: start a drag, switch Wi-Fi off for about 20 s, then check that the monitor is gone and nothing is stuck.
- **Open:** in the first run, one stream closed by itself about 12 s after it started, before any drop. The cause isn't known yet: it matched the 10 s heartbeat, as if the deck's 2 s stats hadn't reached the PC. Later runs held steady.

## 8. Displays › Monitors: the PC's own monitors

Capability `display.monitors` (same module). On GNOME, Wayland or X11, it reads `org.gnome.Mutter.DisplayConfig.GetCurrentState`, which GNOME Settings uses too. Other desktops get `unsupported` with a plain reason (KDE, Sway, Windows, no session). It is `degraded` (read only) when GNOME sets `ApplyMonitorsConfigAllowed` false.

| Method | Scope / risk | |
|---|---|---|
| `display.monitors` | `monitor.read`, read | Monitors (connector, name, every mode with refresh and allowed scales, built-in, `virtual` for Extra Display), logical screens (x, y, scale, rotation 0–7, main), `layout_mode`, `can_change`, `revert_after_s`, `pending` |
| `display.arrange` | **`display.configure`**, consequential | A whole new layout of the real monitors, checked against what the PC has (modes, scales, one main screen, no Extra Display monitors), then `ApplyMonitorsConfig` method 1 (**temporary**) |
| `display.keep` | `display.configure`, benign | Applies the same layout again with method 2 (persistent, so GNOME remembers it) |
| `display.revert` | `display.configure`, benign | Puts the old layout back now |
| `display.profiles` | `monitor.read`, read | The saved layouts: name, `current` (it's on now), `missing` (names of monitors it needs that aren't connected) |
| `display.save_profile` | `display.configure`, benign | Saves the real screens as they are now under a name, replacing one of the same name. Up to 20. Not during a trial |
| `display.apply_profile` | `display.configure`, consequential | Switches to a saved layout, as the same trial as `arrange` |
| `display.delete_profile` | `display.configure`, benign | Deletes a saved layout |

A trial reverts by itself after **15 s** unless `keep` arrives, whatever happens to the deck, just like GNOME's own "Keep changes?". A change that has begun runs to its end even if the deck drops out (`trial.rs`). If GNOME refuses `keep` or `revert`, the trial and its countdown go on. Going back is retried for 4 s if GNOME refuses, and for as long as it takes if GNOME is frozen. It also happens when the agent stops: stopping then waits up to 5 s instead of the usual 0.3 s. Only one trial at a time; only the deck that started it can settle it. `display.configure` isn't a default scope. The owner grants it on the PC: `glassdeck devices grant "<deck>" display.configure`.

The deck's **Displays › Monitors** tab draws the real arrangement to scale. Each screen has its name in its top-right corner: tap it for the settings, drag it to move the screen. Windows dropped on **Minimise** or **Close** (bottom left) do just that. Rotated screens are turned, and Extra Display screens are dashed and fixed. A dragged screen snaps against the nearest side of another without overlapping. Each monitor has resolution (with refresh rate), scale, rotation and main-screen controls. Apply asks first, then shows **Keep these settings?** with the countdown and Keep / Undo. Without the scope, the page shows the exact grant command and stays read-only.

No trial starts while a virtual monitor (Extra Display, remote desktop) is on or starting, and Extra Display doesn't start during a trial. These layouts leave virtual monitors out, and GNOME refuses a layout that doesn't start at 0,0 ("Logical monitors positions are offset", checked in a headless GNOME). With an Extra Display on the left, going back would fail.

When the countdown ends, the deck reads the layout before it says anything. It says so if the old one didn't come back, or if the PC doesn't answer.

**Saved layouts** are in `~/.local/share/glassdeck/display-profiles.json` on the PC, so every deck sees the same ones. Each monitor is remembered by make, model and serial number: on another port it's found again, and a different monitor on the old port isn't mistaken for it. If one isn't connected, the switch is refused and names it. A damaged file is reported, never written over. On the deck they're behind **Layouts**, beside the apps on the Monitors tab. The button only shows if the PC has these methods and the deck may change monitors.

Read live from the i7 (2026-12-04): DP-1 Lenovo 24" main, at 1920×1080@60. It also offers 99.93 Hz. HDMI-1 RTK 27" turned 90° on its right. Changing the layout hasn't been tried on the real PC yet; that waits for Tada.


## 9. Placement, big frames, input modes and quality (2026-12-04)

- **Other screens stay exactly as they were.** GNOME has no saved layout that includes the virtual monitor, so it builds a default one when the monitor appears, which turned Tada's portrait RTK back to landscape. The agent saves the real screens' layout before starting. Once video flows (first frame plus 1 s), it puts them back exactly and places the extra screen next to the main one: `side` is left by default, or right, above or below. After stopping, it checks the layout and restores it if needed. All changes are temporary configs.
- **Frames over 64 KiB.** The deck's client used to cap every WebSocket message at the RPC limit (64 KiB). A 1080p frame of real content is bigger: 128 KB was measured right after placement. The deck failed the read and closed the stream. Video streams now allow 8 MiB (#93). Verified on the EliteBook with a 60 fps video on the extra screen: 42 s live, 5 frames over 64 KiB received.
- **Why a stream ended** is now logged on both the display loop and the socket (#87).
- **Trackpad mode** (#98): a toggle on the overlay, **removed from the deck's overlay in #202** (2026-12-09); Tao's Android tablet still has it (§12). One finger moves the pointer relative to where it is, a tap clicks, tap-then-hold drags, two fingers scroll, a two-finger tap right-clicks. Only the deck changes. Since 2026-12-05 the motion goes as `move` (Mutter `NotifyPointerMotionRelative`), not as an absolute spot on the virtual monitor: before, the pointer stopped at the display's edge and only slid up and down, as if there were a barrier. Checked on the i7: relative moves cross from HDMI-1 onto DP-1 and back. With an older agent the deck still sends `pointer`.
- **On-screen keyboard** (#99): a QWERTY board, sticky Ctrl/Alt/Super/Shift (one tap = next key, two = locked), and shortcut buttons. Also removed from the deck's overlay in #202; the Android tablet keeps its own.
- **Quality** (#101): the Sharpness preset scales this screen's size (full, 3/4, half). The Smoothness preset is adaptive (up to 20 Mbit/s), sharp at 60 fps, or weak Wi-Fi (30 fps, up to 5 Mbit/s). Within the cap, `abr::Abr` picks 3, 5, 8, 12 or 20 Mbit/s from the deck's 2 s stats (decoder backlog, new drops, uneven travel) and from its own full send queue. It steps down after about 4 s of lost or waiting frames, or 8 s of uneven travel alone; up after 16 s of clean video, twice as long after every step down; and at most once every 10 s. Reports with fewer than 20 new frames don't count as clean or uneven. Until 2026-12-08 it used the gaps between arrivals, which a screen that changes irregularly makes uneven by itself. A change restarts the encoder; the new key frame comes in about 0.2 s (measured on the i7).
- **The capture restarts after every layout change** (2026-12-07). On GNOME 50.1, once the screens are rearranged, and the agent's own placement does that, a running capture gets nothing more: no windows and no pointer. The PC's mouse seemed unable to reach the extra screen. Only the next bitrate change woke it up. The agent now listens to Mutter's `MonitorsChanged` and restarts the capture 0.3 s after the last signal. Checked in a headless GNOME with `examples/placing_check.rs`: 60 pointer moves after a change gave 0 frames before, 60 now. This also corrects §5: the pointer alone does produce frames there, as long as the capture is alive.
- **The pointer isn't in the picture on its own, and a second capture must not be used for it** (2026-12-08). With real monitors the graphics card draws the pointer. Mutter 50.1 then doesn't draw it on a virtual monitor and paints nothing when it moves. #192 added a `RecordMonitor` capture of the extra screen with the pointer embedded. Tada confirmed that the pointer was fine with it, but it crashed the whole desktop: if the virtual monitor goes away while that capture runs, Mutter asks whether the pointer is on a monitor that no longer exists (`meta_backend_is_hw_cursors_inhibited` → `meta_logical_monitor_get_layout`, signal 11). Stopping the capture first isn't enough, because the agent can also be killed. A headless GNOME can't show this crash: without real monitors Mutter never asks. Instead (2026-12-09), the window extension (`gnome/glassdeck-windows@glassdeck`) repaints a 1x1 actor with nothing in it on each `Meta-*` monitor when the pointer moves, changes shape or is hidden or shown there, or leaves it. The picture that repaint produces has the pointer in it, because the stream uses an embedded cursor and system-memory buffers (`record_to_buffer` with `FORCE_CURSORS`; DMA-BUF caps would take the blit path, with no pointer). Asking for a redraw of an area (`queue_redraw_with_clip`) gives no picture; a repaint of an actor there does. The extension holds no monitor or capture. Headless, with moves imitated by the cursor tracker's `position-invalidated` signal and the pointer still: 0 pictures a second without it, 60 with it, 1 picture after a shape change and 1 when the pointer leaves, nothing for other screens, and the same after a rearrangement. 25 opens and closes with the pointer moving on the screen, half with the capture still running: no crash and no critical warning. Shipped as #197 (extension v4). On Archie's real monitors Tada confirmed on 2026-12-09 that the pointer shows and moves on an empty Extra Display. A new version of the extension only takes effect after logging out and back in.
- **PipeWire going away while the extra screen is captured crashes GNOME** (Mutter 50.1, checked 2026-12-09). It's a different fault from the pointer capture above: Mutter closes the stream itself after a PipeWire connection error, and while it cleans up it reads a stream that is already freed (`pipewire_loop_source_dispatch` → `meta_screen_cast_virtual_stream_src_dispose` → `meta_backend_get_monitor_manager`, named with Ubuntu's debug symbols from the 2026-12-08 23:27 test crash). Tried in an isolated headless GNOME, 4 times each: killing PipeWire crashed it 3 times out of 4. A normal stop, the capture process killed, the agent's D-Bus client killed with `-9`, WirePlumber killed, and a capture size Mutter can't make never did. So GlassDeck can't trigger it by itself, as far as these cases go: the agent never restarts PipeWire, it only reads its graph. On Archie PipeWire only stopped at log-outs and restarts from 2026-11-25 to 2026-12-09, and Mutter never logged a PipeWire connection error. **Close Extra Display before restarting PipeWire** (`systemctl --user restart pipewire`, or a sound fix that does it). Not tried: real monitors, and PipeWire crashing by itself instead of being killed.
- **The crash on 2026-12-04 at 16:13 is still unexplained** (written 2026-12-09, from Archie's journal and Mutter 50.1's source; there is no core dump). Most closes don't crash: about 27 of 29 from 12-04 to 12-08.
  - *Proven, from the journal:* Archie woke from 33 minutes of sleep at 16:11:26 (`PM: suspend exit`). At 16:11:27 gnome-shell logged `clutter_frame_clock_dispatch: runtime check failed: (frame_clock->mode == CLUTTER_FRAME_CLOCK_MODE_PASSIVE)`, the only one since 12-03. Extra Display opened at 16:11:47, 21 s after the wake, and was placed at 16:11:48. GNOME Settings was started at 16:12:43. The deck closed the stream at 16:13:06.582. Mutter logged `Removed virtual monitor Meta-0` in the same millisecond, then a `meta_display_get_monitor_in_fullscreen` assertion at 16:13:06.655. The agent found the layout already right and changed nothing (16:13:06.704). gnome-shell crashed with signal 11 at 16:13:08.948, with only `init.js:20` (the main loop) on its JavaScript stack, so the fault was in C.
  - *Proven, ruled out:* the pointer capture of #192 didn't exist then, and the bitrate never changed and the capture never restarted in that session. PipeWire going away (above) needs PipeWire killed, and no PipeWire error was logged. A wake alone doesn't crash it: removals that came 1½ to 3 hours after a wake (12-03 from 23:30, 12-04 20:40, 12-08 23:04) didn't crash. Neither does GNOME Settings alone (opened 12-04 09:51, six removals after it, no crash). Restarting the capture (bitrate changes, rearrangements) can't meet a missing monitor: the stream pauses, its watches go, and on the next start Mutter looks the monitor's view up again. The same size causes no monitor reload. About 30 such restarts on 12-08 caused none.
  - *Likely, not proven:* no virtual monitor existed at 16:11:27, so the clock check failed on a real monitor's clock, fired by its own timer while the clock was idle. That shouldn't happen: the timer only fires for a scheduled clock. So right after the wake, a real monitor's frame clock was in a state it shouldn't be in. How it got there isn't clear from the source. `clutter_frame_clock_inhibit` and `clutter_frame_clock_set_mode` move a scheduled clock to idle, but both also disarm the timer or schedule the clock again. It is the only session that opened and closed within two minutes of a wake. The others came an hour or more after one. The guess is that the monitor rebuild at 16:13:06 met that clock. No known Mutter or Ubuntu report matches this warning.
  - *Unknown:* what crashed 2.4 s after the removal; whether GNOME Settings did anything to the displays at 16:12:43; whether the timing after a wake matters at all. A headless GNOME can't show it, because it neither sleeps nor has real monitors. Trying it means closing Extra Display within two minutes of a wake, on a machine where a crash costs nothing, never on Archie.
  - *Another way to crash it, from the source:* switching the extra screen off in GNOME Settings › Displays while it's captured. `view_from_src` then returns NULL, and the next monitor change crashes in `setup_view` or `record_to_buffer`, or aborts in `meta_stage_remove_watch`. GlassDeck never does that: a layout trial is refused while Extra Display is open. Mutter 50.2 to 50.4 have the same code. The Extra Display page says so (#198).
  - **Until this is understood:** close Extra Display only from GlassDeck (the deck's button, or Esc), never in Settings › Displays. Save your work on the PC before closing it, or before anything that restarts the agent. Don't close it, or restart the agent while it's open, in the first few minutes after the PC wakes. Close it before restarting sound services (PipeWire or WirePlumber, or a sound fix that does so).
- **Not measured yet:** latency with the adaptive bitrate.

## 10. Displays › Remote Desktop: Archie's screen while travelling (2026-12-05)

Called Mobile Display until 2026-12-07; the page id (`mobile-display`) and `ui/deck-mobile.js` keep the old
name. Not the same as Extra Display. Extra Display uses the deck as a second monitor
for the PC. Remote Desktop is for reaching a PC at home from anywhere:

- The deck saves each PC by its Tailscale name (for example
  `archie-ms-7d46.<tailnet>.ts.net:8788`), not its LAN IP, so it connects both at
  home and away. Discovery never replaces a saved name, only a stale IP.
- **Power on / Shut down** go to a paired PC that stays on at home (the N95):
  `net.wake` / `net.shutdown` for the known hosts in its config. That PC must
  grant the deck `power.shutdown` (`glassdeck devices grant "<deck>" power.shutdown`).
  When no such PC answers, the deck falls back to its own Wake-on-LAN, which only
  works on the same network.
- The page asks every paired PC (`gd_refresh`), so the N95 is found even if the deck
  hadn't talked to it yet.
- **Connect** (**Power on and connect** when the PC is off) wakes it if needed, waits up
  to two minutes for its agent to answer, then opens the system's RDP client (`mstsc /v:<address>` on
  the Windows deck) through the `deck_remote_desktop` command. GNOME has two RDP services, and the
  agent's `power.session` says which one to use:
  - **Logged in at the PC:** Desktop Sharing, the desktop that's already running. Its port is the next
    free one after Remote Login's (3390 on the i7), so the agent reads it from the service.
    GNOME Shell stops all desktop sharing while the screen is locked (`allowScreencast` in its
    `sessionMode.js`), so the deck says the PC is locked instead of connecting. It doesn't unlock it.
  - **Nobody logged in:** Remote Login (system mode, port 3389), the login screen. With a session
    already running it can only offer to stop that session, so the deck doesn't use it then.
  - An agent without `power.session` gets the login screen, as before. If the question fails any
    other way, the deck shows the error and opens nothing.
  - Both services listen on every interface. The PC's own firewall has to limit them to the LAN and
    Tailscale; on the i7 it has been on since 2026-12-07.
- The two services have separate names and passwords, neither of them a Linux or Microsoft account:
  `grdctl --system rdp set-credentials` for Remote Login, `grdctl rdp set-credentials` (as the user)
  for Desktop Sharing. The deck asks for each name once per PC and fills it in through mstsc's
  `UsernameHint` registry value for that address. It never handles the password.

## 11. Extra Display from the Windows PC server (pc/)

Tao's PC runs the PowerShell server, not the agent, so the same idea has its own small protocol. The messages are the ones in section 2; only the way they travel differs. Code: `pc/GlassDeck.Display.cs` and `pc/GlassDeck.Display.ps1`.

- **HTTP, with the PIN:** `GET /display` → `{supported, reason, driver, running, width, height}`. `POST /display {op: "start", width, height, fps}` → `{port, token, width, height}`. `POST /display {op: "stop"}`. The token is random, works once and lasts 30 s.
- **Stream:** TCP port 8789. The tablet sends `{"token":"…"}` and a newline. From then on each message, both ways, is a big-endian u32 length and then that many bytes. PC → tablet: the type byte and payload of section 2 (config, key, delta, bye). Tablet → PC: the JSON of section 2, at most 4096 bytes.
- A wrong, used or expired token is closed without an answer. Every other ending sends `bye`.
- **Starting again with the same size and rate** keeps the display and gives a new token; the new connection replaces the old one. Another size starts over.
- **The tablet has to be heard every 10 s** (it sends `stats` every 2 s). A silent one is dropped and the display ends, unless it has just asked for a new token: then only the old connection ends. After a connection drops, the display waits 10 s for the tablet to come back.
- **Capture and encoding:** ffmpeg, the first of these that works: Desktop Duplication with NVENC, Desktop Duplication with x264, GDI capture with x264 (at most 30 fps). The pointer is in the picture, so there are no `cursor` messages. ffmpeg writes FLV, which gives each frame's length, so a frame goes out when it's complete.
- ffmpeg can't make a key frame on request or change its bitrate, so both restart it. Every connection has its own encoder, which is why each one starts with a key frame. Bitrate tiers and rules are those of `abr.rs`.
- If capturing stops for a moment (Windows asks for permission, the resolution changes), the last key frame is repeated every 1.5 s until it works again, for up to a minute. Before the first picture, an empty message of type 0 goes out instead, so a slow start doesn't look like a lost connection. The tablet ignores types it doesn't know.
- A way of capturing that has worked gets 15 s to recover before the next one is tried. On a fallback, the best one is tried again after 30 s, then after twice as long each time.
- **Input** (`pc/GlassDeck.DisplayInput.cs`): `pointer`, `move`, `wheel` and `key` through SendInput, `touch` through Windows' touch injection with up to 10 fingers. If Windows refuses touch, the first finger is the mouse. `move` starts from where the pointer is, so it crosses onto the other monitors. Keys go as scan codes, so the PC's keyboard layout applies. Everything held is released when the connection ends, or after 5 s of silence. Windows ignores all of it over windows that run as administrator.
- Like the rest of this server, the stream isn't encrypted: it's for the home network, and the installer's firewall rule has to keep it there.

**The virtual monitor** is [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) 25.7.23 (MIT, signed by SignPath Foundation), pinned by SHA-256 in `pc/install.display.ps1`. It exists only while the tablet uses it:

- The server has no admin rights, and adding a device needs them. So it starts the task "GlassDeck Display", which runs the helper (`pc/GlassDeck.DisplayHelper.cs`, compiled into Program Files by the installer) as admin without asking each time.
- The server owns a named pipe that only this user can open. The helper reads one line from it, size and rate, and checks them. It connects without letting the pipe's owner use its identity.
- The helper adds the monitor as a software device and holds it. When the pipe closes, it lets go. When the helper is killed, Windows removes the monitor. After a restart it's always gone.
- `SwDeviceCreate` needs a callback inside a loaded DLL; a C# delegate gives 0x8007007E.
- `pc/GlassDeck.VirtualMonitor.cs` sets the size, and leaves the place to Windows, which remembers it. Real monitors are never arranged or switched off. If Windows itself changed them when the display came or went, they're put back as they were.
- `start` answers at once; the first picture comes when the monitor is up.
- **Known bug in the driver** (their issue #531): it can crash when a virtual and a real monitor are switched, and on one PC the real one stayed black. Fixed on their master, not in a signed release on 2026-12-07. The installer says so before it asks, and saves "If a screen stays black.txt".

**Tested in CI:** the stream and input on a normal monitor (`dev/display-pc-check.mjs`, `dev/display-input-check.mjs`), and the real driver from installing to removing (`dev/display-driver-check.mjs`, its own workflow). **Not tested:** Desktop Duplication and NVENC (CI has no Direct3D, so it uses GDI capture and x264), an RTX card, more than one real monitor, and Windows 11 itself. GitHub's machine is Windows Server in test mode with the driver's signer trusted beforehand, so it doesn't show that a normal PC accepts the driver.

## 12. Extra Display on Tao's tablet (the Android app)

The tablet's side of the Windows PC server's Extra Display: `GET` and `POST /display`, then the stream on port 8789. After a
drop, or 10 s without a frame, it sends `start` again with the same size, so windows stay where they were.

| File | |
|---|---|
| `ui/extra.js` | "Use tablet as a screen" on the Displays page. Hidden if the PC has no `GET /display` |
| `DisplayActivity.java` | Full screen: picture, touch, the bar with Trackpad, Keyboard and Stop. Leaving the app ends the display |
| `DisplayDecoder.java` | MediaCodec straight onto a SurfaceView, always the newest frame |
| `DisplayLink.java`, `Trackpad.java`, `DisplayKeys.java`, `Wire.java` | Connection, gestures, keys and bytes. No Android in them; `android/test.sh` tests them |

To try it without Windows, run `node dev/mock-server.mjs`: `dev/fake-display.mjs` then plays the PC, and can drop out or refuse.
`adb logcat -s GlassDeckDisplay` shows the decoder's name, frame rate and delay every 10 s.

**Tested** on an Android 10 emulator at 2560×1600 against the pretend PC, and the MatePad played the stream at 60 fps with no drops up to 2560×1600 over USB against the pretend PC (2026-12-07). **Not tested yet:** real Wi-Fi, two-finger gestures on a real touchscreen, and the real Windows side. Tao chose not to install Extra Display when Tao's PC was updated (2026-12-09).
