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
// No input, no screen contents, no window list, nothing evaluated.

import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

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
  </interface>
</node>`;

const MAX_TIMEOUT_MS = 30000;
const SETTLE_MS = 500;

function monitorFor(connector) {
    const mm = global.backend.get_monitor_manager();
    const i = mm.get_monitor_for_connector(connector);
    return i >= 0 && i < global.display.get_n_monitors() ? i : -1;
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

export default class GlassDeckWindows extends Extension {
    enable() {
        this._placer = new Placer();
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
    }
}
