# Spike X1: a virtual monitor on GNOME (Extra Display)

**Date:** 2026-12-03 · **Machine:** the i7 (Ubuntu 26.04, GNOME 50.1, Wayland, RTX 3060) · **Script:** [`tools/spikes/x1_virtual_monitor.py`](../../tools/spikes/x1_virtual_monitor.py)

## Question

Can the agent give the deck a real extra monitor (one GNOME arranges windows onto) without the owner clicking through a dialog every time?

## Result: yes

- **API:** Mutter's own `org.gnome.Mutter.ScreenCast` (version 4) on the session bus. Call `CreateSession`, then `Session.RecordVirtual({cursor-mode: 1})`, then `Start`. The stream announces its PipeWire node in `PipeWireStreamAdded`. **No dialog.** The portal route (`org.freedesktop.portal.ScreenCast`, source type VIRTUAL) would ask every time.
- **The monitor appears** as soon as a consumer negotiates the stream: `Meta-0 · MetaVendor · "Virtual remote monitor" · 1920x1080@60`, next to the real DP-1 and HDMI-1. Its size is whatever the consumer asks for in its caps, so the deck can request its own resolution.
- **It disappears** when the session stops. It also disappears if the agent process dies, because Mutter watches the D-Bus sender. Nothing is left behind.
- **Frames:** `video/x-raw, format=BGRA, 1920x1080, max-framerate=60/1, framerate=0/1`. Frames are **damage-driven**: an idle, empty virtual monitor sent 1 frame in 7.5 s. Bandwidth follows activity.
- **Caps gotcha:** asking for a fixed `framerate=60/1` fails negotiation (`not-negotiated`). Request only width and height.

## Encoding (for streaming to the deck)

| Encoder | Available on the i7 |
|---|---|
| ffmpeg `h264_nvenc`, `hevc_nvenc`, `av1_nvenc` (RTX 3060) | yes |
| ffmpeg `h264_vaapi`, `av1_vaapi` | yes |
| GStreamer `nvh264enc` / `vah264enc` / `x264enc` | **no** (gst-plugins-bad/ugly aren't installed) |
| GStreamer `vp8enc` | yes (software only) |

So we either install `gstreamer1.0-plugins-bad` (gives `nvh264enc`; needs sudo, Tada's call) or encode with NVENC another way (the ffmpeg libraries or an NVENC crate).

## What it means for the design

- Extra Display on Linux/GNOME = **Mutter RecordVirtual → PipeWire → NVENC H.264 → deck** (WebCodecs in the Tauri WebView decodes it). Input from the deck goes back through `org.gnome.Mutter.RemoteDesktop` (pointer/touch/keys on the virtual monitor's stream), also with no dialog.
- Capability `display.virtual`: **available** on GNOME ≥ 40 when `org.gnome.Mutter.ScreenCast` exists. **Unsupported** with a plain note on KDE and wlroots compositors until we add their APIs (KDE has its own; wlroots has none).
- Privacy: a virtual monitor shows whatever the owner drags onto it, nothing else. Mirroring a real monitor is a different capability (`display.mirror`) and needs `display.view` consent.
