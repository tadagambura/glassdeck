#!/usr/bin/env python3
"""Writes protocol/v1/<module>.schema.json for the Phase 1 modules (owner: claude-s-breakroom-88).

Run `python3 protocol/v1/gen_modules.py` after changing this file; CI checks the
JSON files match. Conventions:
- JSON Schema 2020-12. Each file is a gd-core SchemaStore bundle: no top-level
  "$id"; every entry in "$defs" carries its own "$id", "urn:glassdeck:v1:<module>:<Type>",
  and is complete on its own (shared types are inlined, no "$ref").
- CamelCase type names: <Method>Params / <Method>Result / <Topic>Event, so
  MethodSpec.params_schema = "urn:glassdeck:v1:audio:SetVolumeParams".
- Objects are closed (additionalProperties: false). A reading the host can't
  take is null, never 0 (PROTOCOL.md §3 rule 4).
- Targets are ids the module itself listed (PROTOCOL.md §3 rule 2).
"""
import json
import pathlib

HERE = pathlib.Path(__file__).parent


def obj(props, required=None, desc=None):
    o = {"type": "object", "properties": props, "required": sorted(required if required is not None else props), "additionalProperties": False}
    if desc:
        o["description"] = desc
    return o


def nul(schema):
    """The same schema, or null when the host can't tell."""
    s = dict(schema)
    t = s.get("type")
    if isinstance(t, str):
        s["type"] = [t, "null"]
    elif "$ref" in s:
        return {"anyOf": [s, {"type": "null"}]}
    return s


def ref(name):
    return {"$ref": f"#/$defs/{name}"}


def arr(items, **kw):
    return {"type": "array", "items": items, **kw}


STR = {"type": "string"}
NAME = {"type": "string", "minLength": 1, "maxLength": 200}
BOOL = {"type": "boolean"}
U64 = {"type": "integer", "minimum": 0}
PCT = {"type": "number", "minimum": 0, "maximum": 100}
NUM = {"type": "number"}
TIME = {"type": "string", "format": "date-time"}
EMPTY = obj({}, desc="No parameters.")
OK = obj({"ok": {"const": True}})
INTERVAL = {"type": "integer", "minimum": 1000, "maximum": 60000, "default": 1000, "description": "How often to push, in ms."}
TOKEN = obj({
    "path": {"type": "string", "pattern": "^/v1/blob/[A-Za-z0-9_-]{16,}$", "description": "GET or PUT it on the same host within expires_s."},
    "expires_s": {"type": "integer", "minimum": 1, "maximum": 60},
}, desc="A single-use bulk transfer token (PROTOCOL.md §2, Bulk).")


def _inline(node, defs, seen=()):
    if isinstance(node, dict):
        r = node.get("$ref")
        if isinstance(r, str) and r.startswith("#/$defs/"):
            name = r.split("/")[-1]
            if name in seen:
                raise ValueError(f"recursive type {name}")
            target = {k: v for k, v in defs[name].items() if k not in ("$id", "$schema")}
            return _inline(target, defs, seen + (name,))
        return {k: _inline(v, defs, seen) for k, v in node.items()}
    if isinstance(node, list):
        return [_inline(x, defs, seen) for x in node]
    return node


def module(mid, title, defs):
    out = {}
    for name, d in defs.items():
        d = _inline(d, defs)
        out[name] = {"$schema": "https://json-schema.org/draft/2020-12/schema", "$id": f"urn:glassdeck:v1:{mid}:{name}", **d}
    return {"title": title, "$comment": "A gd-core SchemaStore bundle; see gen_modules.py.", "$defs": out}


# ------------------------------------------------------------------ system
SENSOR_ID = {"type": "string", "description": "Stable per host, e.g. 'hwmon:nct6687:fan5'.", "minLength": 1}
system = module("system", "system: host facts and live telemetry (scope monitor.read)", {
    "InfoParams": EMPTY,
    "InfoResult": obj({
        "hostname": NAME,
        "os": obj({"name": NAME, "version": STR, "kernel": STR}),
        "desktop": nul(obj({"name": NAME, "session": {"enum": ["wayland", "x11", "tty", "other"]}})),
        "cpu": obj({"model": NAME, "cores": U64, "threads": U64}),
        "gpus": arr(obj({"name": NAME, "vendor": {"enum": ["nvidia", "amd", "intel", "other"]}, "driver": nul(STR)})),
        "memory_total_bytes": U64,
        "boot_time": TIME,
    }),
    "TelemetryParams": obj({"interval_ms": INTERVAL}, required=[]),
    "TelemetryEvent": obj({
        "cpu": obj({
            "util_pct": PCT,
            "per_core_pct": arr(PCT),
            "temp_c": nul(NUM),
            "freq_mhz": nul(NUM),
            "load_avg": arr(NUM, minItems=0, maxItems=3, description="1, 5 and 15 minute load; empty where the OS has none (Windows)."),
        }),
        "gpus": arr(obj({
            "name": NAME,
            "util_pct": nul(PCT), "temp_c": nul(NUM), "fan_pct": nul(PCT), "power_w": nul(NUM),
            "mem_used_bytes": nul(U64), "mem_total_bytes": nul(U64),
        })),
        "memory": obj({"used_bytes": U64, "total_bytes": U64, "swap_used_bytes": U64, "swap_total_bytes": U64}),
        "disks": arr(obj({
            "name": NAME, "mount": nul(STR),
            "total_bytes": nul({**U64, "description": "The mounted file system's size; with no mount, the whole disk's."}),
            "free_bytes": nul({**U64, "description": "Null when the disk isn't mounted."}),
            "read_bps": nul(NUM), "write_bps": nul(NUM), "temp_c": nul(NUM),
        })),
        "net": arr(obj({
            "iface": NAME, "kind": {"enum": ["ethernet", "wifi", "virtual", "other"]}, "up": BOOL,
            "rx_bps": nul(NUM), "tx_bps": nul(NUM),
        })),
        "temps": arr(obj({"id": SENSOR_ID, "chip": NAME, "label": NAME, "value_c": NUM})),
        "fans": arr(obj({
            "id": SENSOR_ID, "chip": NAME, "label": NAME, "rpm": U64,
            "note": nul({**STR, "description": "What the owner says is plugged into this header (config.json modules.system.fans)."}),
        })),
        "uptime_s": U64,
    }, desc="First event after subscribing has null rates (no earlier sample yet)."),
})

# ----------------------------------------------------------------- process
PROC = obj({
    "pid": {"type": "integer", "minimum": 1},
    "start_ticks": {"type": "integer", "minimum": 0, "description": "/proc/<pid>/stat field 22. Echoed back by end so a reused pid is never hit."},
    "name": NAME,
    "user": NAME,
    "cpu_pct": {"type": "number", "minimum": 0},
    "mem_bytes": U64,
    "threads": U64,
    "app_id": nul(STR),
    "protected": {"type": "boolean", "description": "True for the session, desktop and system processes end refuses."},
})
process = module("process", "process: list and end processes (list: monitor.read; end: process.kill, Consequential)", {
    "Process": PROC,
    "ListParams": obj({
        "sort": {"enum": ["cpu", "memory", "name"], "default": "cpu"},
        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
    }, required=[]),
    "ListResult": obj({"processes": arr(ref("Process")), "total": U64}),
    "EndParams": obj({"pid": {"type": "integer", "minimum": 2}, "start_ticks": U64}),
    "EndResult": obj({"how": {"enum": ["terminated", "killed"], "description": "SIGTERM was enough, or SIGKILL after 5 s."}}),
    "ListTopicParams": obj({"interval_ms": INTERVAL, "sort": {"enum": ["cpu", "memory", "name"]}, "limit": {"type": "integer", "minimum": 1, "maximum": 500}}, required=[]),
    "ListEvent": ref("ListResult"),
})

# ------------------------------------------------------------------- audio
NODE = {"type": "integer", "minimum": 0, "description": "PipeWire node id, as listed by mixer."}
VOL = {"type": "number", "minimum": 0, "maximum": 150, "description": "Percent; above 100 amplifies."}
audio = module("audio", "audio: PipeWire mixer (scope audio; set_default and move_stream Consequential, the rest Benign or Read)", {
    "Device": obj({
        "id": NODE, "name": NAME, "node_name": STR, "kind": {"enum": ["output", "input"]},
        "default": BOOL, "volume_pct": VOL, "muted": BOOL,
    }),
    "AppStream": obj({
        "app": {**NAME, "description": "application.name; app_volume targets this."},
        "binary": nul(STR), "icon_name": nul(STR), "kind": {"enum": ["playback", "record"]},
        "streams": U64, "volume_pct": VOL, "muted": BOOL, "active": BOOL,
    }, desc="All of one app's streams of one kind, merged."),
    "Stream": obj({
        "id": NODE, "app": NAME, "binary": nul(STR), "icon_name": nul(STR), "kind": {"enum": ["playback", "record"]},
        "volume_pct": VOL, "muted": BOOL, "active": BOOL,
        "device": {**nul(NODE), "description": "The output (playback) or input (record) it's linked to now, if it's a listed device."},
    }, desc="One stream; stream_set and move_stream target it by id."),
    "MixerParams": EMPTY,
    "MixerResult": obj({"outputs": arr(ref("Device")), "inputs": arr(ref("Device")), "apps": arr(ref("AppStream")), "streams": arr(ref("Stream"))}),
    "StreamSetParams": obj({"id": NODE, "volume_pct": VOL, "muted": BOOL}, required=["id"]),
    "MoveStreamParams": obj({"id": NODE, "device": NODE}),
    "SetVolumeParams": obj({"id": NODE, "volume_pct": VOL}),
    "SetMuteParams": obj({"id": NODE, "muted": BOOL}),
    "SetDefaultParams": obj({"id": NODE}),
    "AppVolumeParams": obj({"app": NAME, "kind": {"enum": ["playback", "record"], "default": "playback"},
                            "volume_pct": VOL, "muted": BOOL}, required=["app"]),
    "Ok": OK,
    "MixerTopicParams": obj({"interval_ms": {**INTERVAL, "default": 1500}}, required=[]),
    "MixerEvent": ref("MixerResult"),
    "LevelsTopicParams": obj({"interval_ms": {"type": "integer", "minimum": 50, "maximum": 2000, "default": 100},
                              "ids": arr(NODE, maxItems=8)}, required=[]),
    "Level": obj({"id": NODE, "peak": {"type": ["number", "null"], "minimum": 0, "maximum": 1},
                  "db": {"type": ["number", "null"], "minimum": -90, "maximum": 0}},
                 desc="The loudest sample since the last event, read from PipeWire; null when the device sent nothing in that time."),
    "LevelsEvent": obj({"levels": arr(ref("Level"), maxItems=8)}),
})

# -------------------------------------------------------------- soundboard
SOUND = {"type": "string", "pattern": "^[A-Za-z0-9._ -]{1,120}$", "description": "File name in the sounds folder, as listed."}
COLOR = {"type": ["string", "null"], "pattern": "^#[0-9A-Fa-f]{6}$"}
soundboard = module("soundboard", "soundboard: pads that play on the host (scope audio; delete is Consequential)", {
    "Sound": obj({"id": SOUND, "name": NAME, "volume_pct": PCT, "color": COLOR, "bytes": U64, "length_ms": nul(U64)}),
    "ListParams": EMPTY,
    "ListResult": obj({"volume_pct": PCT, "items": arr(ref("Sound")), "folder": STR}),
    "PlayParams": obj({"id": SOUND}),
    "PlayResult": obj({"playing": {"type": "boolean", "description": "Play toggles: false means it was playing and is now stopped."}}),
    "StopParams": obj({"id": SOUND}, required=[], desc="Without id: stop everything."),
    "UpdateParams": obj({"id": SOUND, "name": NAME, "volume_pct": PCT, "color": COLOR,
                         "position": {"type": "integer", "minimum": 0}}, required=["id"]),
    "SetVolumeParams": obj({"volume_pct": PCT}, desc="The board's master volume."),
    "DeleteParams": obj({"id": SOUND}, desc="Moves the file to the trash, not a hard delete."),
    "UploadTokenParams": obj({
        "name": NAME,
        "bytes": {"type": "integer", "minimum": 1, "maximum": 8388608},
        "format": {"enum": ["mp3", "wav", "ogg", "flac", "m4a"]},
    }),
    "UploadTokenResult": TOKEN,
    "Ok": OK,
    "PlayingEvent": obj({"playing": arr(obj({"id": SOUND, "pos_ms": U64, "len_ms": nul(U64)}))}),
})

# ------------------------------------------------------------------- media
PLAYER = {"type": "string", "pattern": "^[A-Za-z0-9_.-]{1,200}$", "description": "MPRIS bus name after org.mpris.MediaPlayer2."}
media = module("media", "media: MPRIS players (scope media, Benign)", {
    "Player": obj({
        "id": PLAYER, "name": NAME, "status": {"enum": ["playing", "paused", "stopped"]},
        "can_play_pause": BOOL, "can_next": BOOL, "can_prev": BOOL,
        "title": nul(STR), "artist": nul(STR), "album": nul(STR),
        "length_ms": nul(U64), "position_ms": nul(U64),
        "art": nul(TOKEN),
        "art_url": nul({"type": "string", "pattern": "^https://", "maxLength": 2048,
                        "description": "Artwork on the web, for the deck to fetch itself if it wants; the agent doesn't."}),
    }),
    "PlayersParams": EMPTY,
    "PlayersResult": obj({"players": arr(ref("Player")), "active": nul(PLAYER)}),
    "ControlParams": obj({"player": PLAYER}, required=[], desc="Without player: the active one."),
    "Ok": OK,
    "NowPlayingEvent": obj({"player": nul(ref("Player"))}),
})

# -------------------------------------------------------------------- apps
APP = {"type": "string", "pattern": "^[A-Za-z0-9._-]{1,200}\\.desktop$", "description": "XDG desktop file id, as listed."}
WIN_ID = {"type": "integer", "minimum": 0, "maximum": 4294967295, "description": "A window id from windows."}
apps = module("apps", "apps: installed applications (scope apps.launch, Benign); open windows (scope apps.windows)", {
    "App": obj({"id": APP, "name": NAME, "comment": nul(STR), "categories": arr(STR), "running": BOOL}),
    "ListParams": EMPTY,
    "ListResult": obj({"apps": arr(ref("App"))}),
    "LaunchParams": obj({"id": APP, "monitor": {"type": "string", "pattern": "^[A-Za-z0-9._-]{1,64}$", "description": "Open it on this screen (a connector from display.monitors, such as HDMI-1). Needs apps.place."}}, ["id"]),
    "IconTokenParams": obj({"id": APP, "size": {"type": "integer", "minimum": 16, "maximum": 512, "default": 128}}, required=["id"]),
    "IconTokenResult": TOKEN,
    "Window": obj({"id": U64, "title": STR, "app_id": nul(STR), "app_name": nul(STR), "connector": nul(STR),
                   "x": {"type": "integer"}, "y": {"type": "integer"}, "width": U64, "height": U64,
                   "minimized": BOOL, "maximized": BOOL, "focused": BOOL}),
    "WindowsParams": EMPTY,
    "WindowsResult": obj({"windows": arr(ref("Window"))}),
    "MoveWindowParams": obj({"id": {"type": "integer", "minimum": 0, "maximum": 4294967295, "description": "A window id from windows."},
                             "monitor": {"type": "string", "pattern": "^[A-Za-z0-9._-]{1,64}$", "description": "Connector to move it to."},
                             "fx": {"type": "number", "minimum": -1, "maximum": 1, "default": -1, "description": "Left edge as a fraction of the free width; negative keeps GNOME's spot."},
                             "fy": {"type": "number", "minimum": -1, "maximum": 1, "default": -1, "description": "Top edge as a fraction of the free height; negative keeps GNOME's spot."}},
                            ["id", "monitor"]),
    "ArrangeWindowParams": obj({"id": WIN_ID, "monitor": {"type": "string", "pattern": "^[A-Za-z0-9._-]{1,64}$", "description": "Connector to put it on."},
                                "zone": {"enum": ["full", "left", "right", "top", "bottom", "tl", "tr", "bl", "br", "move"],
                                         "description": "full: maximized; left/right/top/bottom: that half; tl/tr/bl/br: that quarter; move: its own size, centred at fx, fy."},
                                "fx": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5, "description": "For move: the window's centre as a fraction of the work area's width."},
                                "fy": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5, "description": "For move: the window's centre as a fraction of the work area's height."}},
                               ["id", "monitor", "zone"]),
    "WindowActionParams": obj({"id": WIN_ID, "action": {"enum": ["focus", "minimize"], "description": "focus: bring it to the front (unminimizing it); minimize."}}, ["id", "action"]),
    "CloseWindowParams": obj({"id": WIN_ID}, ["id"]),
    "Ok": OK,
})

# ------------------------------------------------------------------- power
DELAY = {"type": "integer", "minimum": 0, "maximum": 3600, "default": 0, "description": "Seconds; cancel stops it until then."}
power = module("power", "power: logind (lock: power.lock, Benign; session: monitor.read, Read; the rest: power.shutdown, Destructive)", {
    "LockParams": EMPTY,
    "SuspendParams": EMPTY,
    "RebootParams": obj({"delay_s": DELAY}, required=[]),
    "ShutdownParams": obj({"delay_s": DELAY}, required=[]),
    "CancelParams": EMPTY,
    "ScheduledResult": obj({"at": nul(TIME), "action": {"enum": ["lock", "suspend", "reboot", "shutdown"]}}),
    "CancelResult": obj({"cancelled": {"type": "boolean", "description": "False when nothing was scheduled."}}),
    "SessionParams": EMPTY,
    "SessionResult": obj({
        "logged_in": {"type": "boolean", "description": "The user has a desktop session open at the PC itself. One opened over remote login doesn't count."},
        "locked": {"type": "boolean", "description": "That session's screen is locked. GNOME refuses desktop sharing until it's unlocked."},
        "share_port": nul({"type": "integer", "minimum": 1, "maximum": 65535, "description": "The RDP port that shares that running desktop; null when sharing is off."}),
    }),
})

# ---------------------------------------------------------------- services
UNIT = {"type": "string", "pattern": "^[A-Za-z0-9:_.@\\\\-]{1,240}\\.service$", "description": "A systemd service unit, as listed (not a template)."}
BUS = {"enum": ["system", "user"], "description": "The system manager, or the desktop user's own (systemctl --user)."}
services = module("services", "services: systemd units (list: monitor.read; start, stop, restart: services.control, Consequential; enable, disable: services.manage, Destructive)", {
    "Unit": obj({
        "name": UNIT, "bus": BUS, "description": STR,
        "load": {"type": "string", "description": "loaded, not-found, masked, ... (systemd's LoadState)."},
        "active": {"type": "string", "description": "active, inactive, failed, activating, deactivating, ..."},
        "sub": {"type": "string", "description": "running, exited, dead, ..."},
        "enabled": nul({"type": "string", "description": "enabled, disabled, static, masked, ... null if it has no unit file."}),
        "protected": {"type": "boolean", "description": "True for units the deck won't stop or disable (the desktop, D-Bus, networking, GlassDeck)."},
    }),
    "ListParams": obj({"bus": {"enum": ["system", "user", "all"], "default": "all"}}, required=[]),
    "ListResult": obj({
        "units": arr(ref("Unit")),
        "buses": obj({"system": BOOL, "user": BOOL}, desc="Which managers answered."),
    }),
    "ActParams": obj({"name": UNIT, "bus": BUS}),
    "Ok": OK,
})

# --------------------------------------------------------------------- hub
WIDGET = obj({
    "id": {"type": "string", "pattern": "^[A-Za-z0-9_-]{1,40}$"},
    "type": {"type": "string", "pattern": "^[a-z0-9_.-]{1,40}$"},
    "x": {"type": "integer", "minimum": 0, "maximum": 5}, "y": {"type": "integer", "minimum": 0, "maximum": 200},
    "w": {"type": "integer", "minimum": 1, "maximum": 6}, "h": {"type": "integer", "minimum": 1, "maximum": 4},
})
BOARD = obj({"id": {"type": "string", "pattern": "^[A-Za-z0-9_-]{1,40}$"}, "name": {"type": "string", "minLength": 1, "maxLength": 64},
             "widgets": arr(WIDGET, maxItems=64)})
BOARDS = arr(BOARD, maxItems=32)
MS = {"type": "integer", "minimum": 0, "description": "Unix time in milliseconds."}
REV = {"type": "integer", "minimum": 0, "description": "Goes up by one on each save. 0 = nothing saved yet."}
hub = module("hub", "hub: settings shared between decks, and the homelab inventory and history (scope hub.sync; boards_put Benign, the rest Read). See docs/HUB.md.", {
    "BoardsGetParams": EMPTY,
    "BoardsDoc": obj({"rev": REV, "boards": BOARDS, "updated_at": nul(TIME), "updated_by": nul(STR)}),
    "BoardsPutParams": obj({"base_rev": REV, "boards": BOARDS}),
    "BoardsPutResult": obj({
        "saved": {"type": "boolean", "description": "False when base_rev wasn't current: another deck saved first. Nothing was saved, and doc is the hub's copy."},
        "doc": ref("BoardsDoc"),
    }),
    "InventoryParams": obj({"at": MS, "host": STR}, required=[]),
    "Item": obj({"host": STR, "kind": {"enum": ["interface", "neighbour", "peer", "container"]}, "key": STR, "data": {"type": "object"}, "since": MS},
                desc="One thing the hub knows about, as of its last change (since, Unix ms)."),
    "InventoryResult": obj({"at": nul(MS), "items": arr(ref("Item"))}),
    "HistoryParams": obj({"host": STR, "metric": {"enum": ["cpu.util_pct", "cpu.temp_c", "memory.used_pct", "gpu.util_pct", "gpu.temp_c"]}, "from": MS, "to": MS}, required=["host", "metric"]),
    "Point": obj({"ts": MS, "v": NUM, "min": NUM, "max": NUM}, required=["ts", "v"]),
    "HistoryResult": obj({"host": STR, "metric": STR, "resolution": {"enum": ["raw", "minute"]}, "points": arr(ref("Point"))},
                         desc="Missing times are absent, not filled in: draw them as gaps."),
    "EventsParams": obj({"from": MS, "to": MS, "host": STR}, required=[]),
    "Event": obj({"ts": MS, "host": STR, "kind": STR, "key": STR, "data": {"type": ["object", "null"]}}, desc="data null: the item went away."),
    "EventsResult": obj({"events": arr(ref("Event"), maxItems=1000)}),
    "ReportEntry": obj({"ts": MS, "kind": {"enum": ["snapshot", "telemetry"]}, "data": {"type": "object"}},
                       desc="One reading an agent queued: a net.snapshot result or a system.telemetry event."),
    "ReportParams": obj({"batch": arr(ref("ReportEntry"), maxItems=120)}),
    "ReportResult": obj({"accepted": {**U64, "description": "Entries recorded now; ones already taken before are skipped, so resending is safe."}}),
})

# --------------------------------------------------------------------- net
IP = {"type": "string", "minLength": 2, "maxLength": 64}
net = module("net", "net: this host's interfaces, routes, LAN neighbours and Tailscale peers for the Cyber Networking map (scope monitor.read, Read). See docs/CYBER.md.", {
    "WanParams": EMPTY,
    "WanTopicParams": obj({"interval_ms": {"type": "integer", "minimum": 10000, "maximum": 600000}}, required=[]),
    "WanProbe": obj({
        "target": {"enum": ["gateway", "first_hop", "dns", "internet"]},
        "host": nul({"type": "string"}),
        "latency_ms": nul({"type": "number", "minimum": 0}),
        "loss_pct": {"type": "number", "minimum": 0, "maximum": 100},
        "ok": {"type": "boolean"},
    }),
    "WanResult": obj({
        "taken_at": MS,
        "probes": arr(ref("WanProbe"), maxItems=8),
        "dns_ms": nul({"type": "number", "minimum": 0}),
        "public_ip": nul({"type": "string"}),
        "verdict": {"enum": ["ok", "local", "router", "isp", "external", "unknown"]},
        "evidence": arr({"type": "string"}, maxItems=8),
    }),
    "SnapshotParams": EMPTY,
    "HostParams": obj({"host": NAME}),
    "HostActionResult": obj({"host": NAME, "done": BOOL, "detail": STR}),
    "Interface": obj({
        "name": NAME, "kind": {"enum": ["ethernet", "wifi", "tailscale", "docker", "bridge", "veth", "loopback", "other"]},
        "up": BOOL, "mac": nul(STR), "addrs": arr(obj({"addr": IP, "prefix": {"type": "integer", "minimum": 0, "maximum": 128}})),
    }),
    "Route": obj({"dst": STR, "gateway": nul(IP), "dev": NAME, "src": nul(IP)}),
    "Neighbour": obj({"ip": IP, "mac": nul(STR), "dev": NAME, "state": STR,
                      "name": nul({"type": "string", "maxLength": 64, "description": "What the network calls this address: a hint the device itself may have chosen, never an identity."}),
                      "name_src": {"enum": ["reverse-dns", None]}}, required=["ip", "mac", "dev", "state"], desc="From the kernel's neighbour table: confirmed on that link."),
    "Peer": obj({
        "host": NAME, "dns": STR, "os": STR, "ips": arr(IP), "online": BOOL,
        "path": {"enum": ["direct", "relay", "idle"], "description": "direct: a direct connection now; relay: through DERP; idle: no traffic, so no path yet."},
        "relay": nul(STR), "last_seen": nul(TIME),
    }),
    "Tailscale": obj({"state": STR, "self": ref("Peer"), "peers": arr(ref("Peer"))}),
    "DockerNetwork": obj({"id": STR, "name": NAME, "driver": STR, "subnets": arr(STR), "gateway": nul(IP)}),
    "Container": obj({
        "id": STR, "name": NAME, "image": STR, "state": STR, "status": STR,
        "ports": arr(obj({"private": U64, "public": nul(U64), "proto": STR, "ip": nul(IP)})),
        "networks": arr(obj({"name": NAME, "ip": nul(IP)})),
    }),
    "Docker": obj({"networks": arr(ref("DockerNetwork")), "containers": arr(ref("Container"))}, desc="Read-only, from the Docker Engine API on the local socket."),
    "SnapshotResult": obj({
        "interfaces": arr(ref("Interface")), "routes": arr(ref("Route")), "neighbours": arr(ref("Neighbour")),
        "tailscale": {"anyOf": [ref("Tailscale"), {"type": "null"}]},
        "docker": {"anyOf": [ref("Docker"), {"type": "null"}]},
        "notes": arr(STR, description="Plain reasons for anything missing, e.g. Tailscale isn't running."),
        "taken_at": TIME,
        "known": arr(obj({"host": NAME, "ip": IP, "source": STR, "can_wake": BOOL, "can_shutdown": BOOL}), maxItems=32,
                     description="Tada's own hosts from modules.net.known_hosts, pinged so the neighbour table has them."),
    }, required=["interfaces", "routes", "neighbours", "tailscale", "docker", "notes", "taken_at"]),
    "ConnectionsParams": obj({"listening": {"type": "boolean", "default": True}}, required=[]),
    "Connection": obj({
        "proto": {"enum": ["tcp", "udp"]}, "local": IP, "local_port": U64, "remote": nul(IP), "remote_port": nul(U64), "state": STR,
        "pid": nul(U64), "process": nul(STR),
    }, desc="pid and process are null for sockets of processes this agent's user can't see into."),
    "ConnectionsResult": obj({"connections": arr(ref("Connection"), maxItems=1000), "total": U64, "unowned": U64}),
})

# --------------------------------------------------------------- registry
DEVID = {"type": "string", "minLength": 1, "maxLength": 200, "description": "The device's key fingerprint (its identity), or an id Tada chose for a device with no agent."}
CK_IF = obj({
    "name": NAME, "kind": {"enum": ["ethernet", "wifi", "tailscale", "other"]}, "mac": nul(STR),
    "addrs": arr({"type": "string", "maxLength": 64}, maxItems=16, description="CIDR, e.g. 192.168.1.20/24"),
    "up": BOOL, "ssid": nul(STR), "signal_dbm": nul(NUM), "speed_mbps": nul(NUM),
}, required=["name", "kind", "mac", "addrs", "up"])
CHECKIN = obj({
    "hostname": NAME, "os": STR, "agent_version": STR,
    "interfaces": arr(CK_IF, maxItems=16),
    "gateway": nul(STR), "subnet": nul(STR), "dns": arr(STR, maxItems=8),
    "services": arr(obj({"name": NAME, "running": BOOL}), maxItems=32),
    "health": nul(obj({"cpu_pct": nul(PCT), "memory_pct": nul(PCT), "uptime_s": nul(U64)})),
    "neighbours": arr(STR, maxItems=256, description="IPv4 addresses in this device's neighbour table (the controller uses them to avoid conflicts)."),
    "controller": BOOL,
}, required=["hostname", "os", "agent_version", "interfaces"], desc="What an agent says about itself. Its identity comes from its key, not from this.")
DEV = {"type": "object", "description": "A device: intended config (from Tada), the last check-in (observed), and derived status and discrepancies."}
registry = module("registry", "registry: Archie's Network devices, check-in and reconciliation (docs/REGISTRY.md). list/device/dhcp_plan monitor.read Read; checkin registry.checkin Benign; update Consequential; approve/revoke/remove Destructive (registry.admin).", {
    "ListParams": EMPTY,
    "ListResult": obj({"devices": arr(DEV), "controller_started": MS, "recovering": BOOL, "at": MS}),
    "DeviceParams": obj({"id": DEVID}),
    "DeviceResult": obj({"device": DEV, "events": arr({"type": "object"}, maxItems=200)}),
    "CheckinParams": CHECKIN,
    "CheckinResult": obj({"trust": {"enum": ["pending", "registered", "revoked"]}, "events": arr(STR), "interval_ms": U64}),
    "UpdateParams": obj({
        "id": DEVID, "name": NAME, "role": {"enum": ["root", "admin", "associate"]}, "parent": nul(DEVID),
        "location": nul({"type": "string", "maxLength": 100}), "notes": nul({"type": "string", "maxLength": 1000}), "always_on": BOOL,
        "interfaces": arr(obj({"mac": {"type": "string", "pattern": "^[0-9A-Fa-f]{2}(:[0-9A-Fa-f]{2}){5}$"}, "name": nul(STR),
                               "reserved_ip": nul(STR), "static_ip": nul(STR)}, required=["mac"]), maxItems=16),
        "expectations": arr(obj({"service": NAME, "may_restart": BOOL}, required=["service"]), maxItems=32),
    }, required=["id"]),
    "OkResult": obj({"ok": {"const": True}, "added": BOOL}),
    "DhcpPlanParams": obj({"pool_start": STR, "pool_end": STR}, required=[]),
    "DhcpPlanResult": obj({"ok": BOOL, "subnet": STR, "gateway": STR, "pool": {"type": ["object", "null"]},
                           "proposals": arr(obj({"device": STR, "interface": STR, "mac": STR, "ip": STR, "why": STR})), "reason": nul(STR)},
                          desc="Proposed DHCP reservations to enter on the router. ok false: reason says what's missing; nothing is guessed."),
})

ALL = {"system": system, "process": process, "audio": audio, "soundboard": soundboard, "media": media, "apps": apps, "power": power, "services": services, "hub": hub, "net": net, "registry": registry}

if __name__ == "__main__":
    for mid, schema in ALL.items():
        (HERE / f"{mid}.schema.json").write_text(json.dumps(schema, indent=2, ensure_ascii=False) + "\n")
    print("wrote", ", ".join(f"{m}.schema.json" for m in ALL))
