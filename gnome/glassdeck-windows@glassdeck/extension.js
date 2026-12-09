// GlassDeck window placement (docs/DISPLAY.md §9).
//
// On Wayland an ordinary program can't say where a window goes; only the shell
// can. GlassDeck's agent launches an app the deck asked for, and wants it on
// the monitor the deck picked. One method, on the owner's session bus:
//
//   PlaceNext(app_id, connector, timeout_ms) -> armed
//       The next window of app `app_id` (a desktop id such as "code.desktop")
//       that opens within `timeout_ms` (at most 30 s) is moved to the monitor
//       on `connector` (such as "HDMI-1"). One-shot. Returns false if there is
//       no such monitor. Apps that restore their own position just after they
//       open (Electron) are moved back once more after half a second.
//
//   ListWindows() -> json
//       The owner's normal windows as a JSON array, bottom to top: id, title, app_id,
//       connector, x, y, width, height (frame, global layout pixels),
//       minimized, maximized, focused. Titles can be private; the agent only
//       hands them to a deck granted apps.windows.
//
//   MoveWindow(id, connector, fx, fy) -> moved
//       Moves window `id` to the monitor on `connector`, with its top-left at
//       fraction fx, fy (0..1) of that monitor's work area; a negative fx or fy
//       keeps GNOME's own spot on the new monitor. A maximized window stays
//       maximized there. Returns false if the window or monitor is gone.
//
//   ArrangeWindow(id, connector, zone, fx, fy) -> done
//       Puts window `id` on the monitor on `connector`, in `zone` of its work
//       area: full (maximized), left, right, top, bottom (halves), tl, tr, bl,
//       br (quarters), or move: its own size, its centre at fraction fx, fy.
//       Unminimizes it and brings it to the front. False if it's gone or
//       can be neither moved nor resized.
//
//   WindowAction(id, action) -> done
//       focus (bring to the front), minimize, or close (asks the app to close,
//       as its X button does, so unsaved work still asks on the PC). False
//       if it's gone or doesn't allow that.
//
// It also keeps the pointer moving on an Extra Display (VirtualPointer below).
//
// No input, no screen contents, nothing evaluated.

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const BUS_NAME = 'org.glassdeck.Windows';
const OBJECT_PATH = '/org/glassdeck/Windows';
const INTERFACE = `
<node>
  <interface name="org.glassdeck.Windows">
    <method name="PlaceNext">
      <arg type="s" direction="in" name="app_id"/>
      <arg type="s" direction="in" name="connector"/>
      <arg type="u" direction="in" name="timeout_ms"/>
      <arg type="b" direction="out" name="armed"/>
    </method>
    <method name="ListWindows">
      <arg type="s" direction="out" name="json"/>
    </method>
    <method name="MoveWindow">
      <arg type="u" direction="in" name="id"/>
      <arg type="s" direction="in" name="connector"/>
      <arg type="d" direction="in" name="fx"/>
      <arg type="d" direction="in" name="fy"/>
      <arg type="b" direction="out" name="moved"/>
    </method>
    <method name="ArrangeWindow">
      <arg type="u" direction="in" name="id"/>
      <arg type="s" direction="in" name="connector"/>
      <arg type="s" direction="in" name="zone"/>
      <arg type="d" direction="in" name="fx"/>
      <arg type="d" direction="in" name="fy"/>
      <arg type="b" direction="out" name="done"/>
    </method>
    <method name="WindowAction">
      <arg type="u" direction="in" name="id"/>
      <arg type="s" direction="in" name="action"/>
      <arg type="b" direction="out" name="done"/>
    </method>
  </interface>
</node>`;

const MAX_TIMEOUT_MS = 30000;
const SETTLE_MS = 500;

function monitorFor(connector) {
    const mm = global.backend.get_monitor_manager();
    const i = mm.get_monitor_for_connector(connector);
    return i >= 0 && i < global.display.get_n_monitors() ? i : -1;
}

// Mutter 18 has is_maximized(); older ones get_maximized() flags
const isMax = w => (w.is_maximized ? w.is_maximized() : w.get_maximized() !== 0);

// GNOME 49 dropped maximize()'s flags argument
function maximize(w) {
    if (w.maximize.length === 0)
        w.maximize();
    else
        w.maximize(Meta.MaximizeFlags.BOTH);
}

// any maximize flag: also a window tiled to one side (Super+Left), which
// is maximized vertically only and would otherwise keep its tile size
const maxFlags = w => (w.get_maximize_flags ? w.get_maximize_flags() : w.get_maximized());

function unmaximize(w) {
    if (!maxFlags(w))
        return;
    if (w.unmaximize.length === 0)
        w.unmaximize();
    else
        w.unmaximize(Meta.MaximizeFlags.BOTH);
}

// zone -> [x, y, width, height] as fractions of the work area
const ZONES = {
    left: [0, 0, 0.5, 1], right: [0.5, 0, 0.5, 1],
    top: [0, 0, 1, 0.5], bottom: [0, 0.5, 1, 0.5],
    tl: [0, 0, 0.5, 0.5], tr: [0.5, 0, 0.5, 0.5],
    bl: [0, 0.5, 0.5, 0.5], br: [0.5, 0.5, 0.5, 0.5],
};

// monitor index -> connector of the first real monitor shown there
function connectorOf(i) {
    const mm = global.backend.get_monitor_manager();
    for (const lm of mm.get_logical_monitors()) {
        if (lm.get_number() !== i)
            continue;
        const mons = lm.get_monitors();
        return mons.length ? mons[0].get_connector() : null;
    }
    return null;
}

class Placer {
    constructor() {
        this._rules = new Map(); // app id -> {connector, until}
        this._timers = new Set();
        this._created = global.display.connect('window-created', (_d, w) => this._onWindow(w));
    }

    PlaceNext(appId, connector, timeoutMs) {
        if (typeof appId !== 'string' || !/^[A-Za-z0-9._-]{1,200}\.desktop$/.test(appId))
            return false;
        if (monitorFor(connector) < 0)
            return false;
        const ms = Math.min(Math.max(Number(timeoutMs) || 0, 1000), MAX_TIMEOUT_MS);
        this._rules.set(appId, {connector, until: GLib.get_monotonic_time() + ms * 1000});
        return true;
    }

    _windows() {
        return global.display.list_all_windows().filter(w =>
            w.get_window_type() === Meta.WindowType.NORMAL && !w.is_skip_taskbar());
    }

    ListWindows() {
        const focus = global.display.get_focus_window();
        const tracker = Shell.WindowTracker.get_default();
        return JSON.stringify(global.display.sort_windows_by_stacking(this._windows()).map(w => {
            const r = w.get_frame_rect();
            const app = tracker.get_window_app(w);
            const m = w.get_monitor();
            return {
                id: w.get_id(),
                title: w.get_title() || '',
                app_id: app ? app.get_id() : null,
                app_name: app ? app.get_name() : null,
                connector: m >= 0 ? connectorOf(m) : null,
                x: r.x, y: r.y, width: r.width, height: r.height,
                minimized: w.minimized,
                maximized: isMax(w),
                focused: w === focus,
            };
        }));
    }

    MoveWindow(id, connector, fx, fy) {
        const w = this._windows().find(x => x.get_id() === id);
        const i = monitorFor(connector);
        if (!w || i < 0)
            return false;
        if (w.minimized)
            w.unminimize();
        if (w.get_monitor() !== i)
            w.move_to_monitor(i);
        if (fx >= 0 && fy >= 0 && !isMax(w)) {
            const wa = w.get_work_area_for_monitor(i);
            const r = w.get_frame_rect();
            const x = wa.x + Math.round(Math.min(1, fx) * Math.max(0, wa.width - r.width));
            const y = wa.y + Math.round(Math.min(1, fy) * Math.max(0, wa.height - r.height));
            w.move_frame(true, x, y);
        }
        w.activate(global.get_current_time());
        return true;
    }

    ArrangeWindow(id, connector, zone, fx, fy) {
        const w = this._windows().find(x => x.get_id() === id);
        const i = monitorFor(connector);
        if (!w || i < 0 || !(zone === 'full' || zone === 'move' || zone in ZONES))
            return false;
        const now = global.get_current_time();
        if (w.minimized)
            w.unminimize();
        w.unmake_fullscreen();
        if (w.get_monitor() !== i)
            w.move_to_monitor(i);
        if (zone === 'full' && w.can_maximize()) {
            maximize(w);
            w.activate(now);
            return true;
        }
        if (!w.allows_resize() && !w.allows_move())
            return false;
        const wasMax = isMax(w);
        unmaximize(w);
        const wa = w.get_work_area_for_monitor(i);
        let x, y, width, height;
        if (zone === 'move') {
            const r = w.get_frame_rect();
            // a maximized window comes out at 70% of the screen
            width = Math.min(wa.width, wasMax ? Math.round(wa.width * 0.7) : r.width);
            height = Math.min(wa.height, wasMax ? Math.round(wa.height * 0.7) : r.height);
            const at = v => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0.5);
            const cx = at(fx), cy = at(fy);
            x = Math.round(wa.x + cx * wa.width - width / 2);
            y = Math.round(wa.y + cy * wa.height - height / 2);
            x = Math.max(wa.x, Math.min(x, wa.x + wa.width - width));
            y = Math.max(wa.y, Math.min(y, wa.y + wa.height - height));
        } else {
            // full on a window that can't maximize: as big as the work area
            const [zx, zy, zw, zh] = zone === 'full' ? [0, 0, 1, 1] : ZONES[zone];
            x = wa.x + Math.round(zx * wa.width);
            y = wa.y + Math.round(zy * wa.height);
            width = Math.round(zw * wa.width);
            height = Math.round(zh * wa.height);
        }
        if (w.allows_resize())
            w.move_resize_frame(true, x, y, width, height);
        else if (w.allows_move())
            w.move_frame(true, x, y);
        w.activate(now);
        return true;
    }

    WindowAction(id, action) {
        const w = this._windows().find(x => x.get_id() === id);
        if (!w)
            return false;
        const now = global.get_current_time();
        switch (action) {
        case 'focus':
            if (w.minimized)
                w.unminimize();
            w.activate(now);
            return true;
        case 'minimize':
            if (!w.can_minimize())
                return false;
            w.minimize();
            return true;
        case 'close':
            if (!w.can_close())
                return false;
            w.delete(now);
            return true;
        default:
            return false;
        }
    }

    _later(ms, fn) {
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this._timers.delete(id);
            fn();
            return GLib.SOURCE_REMOVE;
        });
        this._timers.add(id);
    }

    _onWindow(w) {
        if (!this._rules.size || w.get_window_type() !== Meta.WindowType.NORMAL)
            return;
        // the app is known once the window is mapped
        this._later(50, () => this._match(w, 0));
    }

    _match(w, tries) {
        const app = Shell.WindowTracker.get_default().get_window_app(w);
        const id = app ? app.get_id() : null;
        const rule = id ? this._rules.get(id) : null;
        if (!rule) {
            if (!id && tries < 10)
                this._later(100, () => this._match(w, tries + 1));
            return;
        }
        this._rules.delete(id);
        if (GLib.get_monotonic_time() > rule.until)
            return;
        const move = () => {
            const i = monitorFor(rule.connector);
            if (i >= 0 && w.get_monitor() !== i) {
                w.move_to_monitor(i);
                console.log(`glassdeck-windows: ${id} -> ${rule.connector} (monitor ${i})`);
            }
        };
        move();
        this._later(SETTLE_MS, move);
    }

    destroy() {
        global.display.disconnect(this._created);
        for (const id of this._timers)
            GLib.source_remove(id);
        this._timers.clear();
        this._rules.clear();
    }
}

// On real monitors the graphics card draws the pointer, so GNOME repaints nothing
// when it moves. An Extra Display (a virtual monitor, Meta-*) only gets a new
// picture after a repaint; that picture does have the pointer in it. So when the
// pointer moves, changes shape, or is hidden or shown there, repaint a 1x1 actor with nothing in it
// on that monitor. (Asking for a redraw of an area isn't enough: only a repaint
// of something on the monitor gives a picture.) Nothing here holds on to a
// monitor or a capture, so nothing is left dangling when the display closes.
class VirtualPointer {
    constructor() {
        this._tracker = global.backend.get_cursor_tracker();
        this._marks = [];
        this._last = null;
        this._read();
        this._changed = Main.layoutManager.connect('monitors-changed', () => this._read());
        this._moved = this._tracker.connect('position-invalidated', () => this._onMove());
        this._shape = this._tracker.connect('cursor-changed', () => this._onMove());
        // hidden while typing, shown again on the next move
        this._shown = this._tracker.connect('visibility-changed', () => this._onMove());
    }

    _clear() {
        for (const m of this._marks)
            m.actor.destroy();
        this._marks = [];
        this._last = null;
    }

    _read() {
        this._clear();
        for (let i = 0; i < global.display.get_n_monitors(); i++) {
            if (!connectorOf(i)?.startsWith('Meta-'))
                continue;
            const {x, y, width, height} = global.display.get_monitor_geometry(i);
            const actor = new Clutter.Actor({x, y, width: 1, height: 1, reactive: false});
            Main.uiGroup.add_child(actor);
            this._marks.push({actor, x, y, width, height});
        }
    }

    _onMove() {
        if (!this._marks.length)
            return;
        const [x, y] = global.get_pointer();
        const on = this._marks.find(m =>
            x >= m.x && y >= m.y && x < m.x + m.width && y < m.y + m.height) ?? null;
        if (on)
            on.actor.queue_redraw();
        // the one it just left too, or the pointer would stay behind there
        if (this._last && this._last !== on)
            this._last.actor.queue_redraw();
        this._last = on;
    }

    destroy() {
        this._tracker.disconnect(this._moved);
        this._tracker.disconnect(this._shape);
        this._tracker.disconnect(this._shown);
        Main.layoutManager.disconnect(this._changed);
        this._clear();
    }
}

export default class GlassDeckWindows extends Extension {
    enable() {
        this._placer = new Placer();
        this._pointer = new VirtualPointer();
        this._exported = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this._placer);
        this._exported.export(Gio.DBus.session, OBJECT_PATH);
        this._owner = Gio.bus_own_name_on_connection(
            Gio.DBus.session, BUS_NAME, Gio.BusNameOwnerFlags.NONE, null, null);
    }

    disable() {
        if (this._owner)
            Gio.bus_unown_name(this._owner);
        this._owner = 0;
        this._exported?.unexport();
        this._exported = null;
        this._placer?.destroy();
        this._placer = null;
        this._pointer?.destroy();
        this._pointer = null;
    }
}
