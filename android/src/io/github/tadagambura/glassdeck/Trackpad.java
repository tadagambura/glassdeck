package io.github.tadagambura.glassdeck;

import java.util.HashMap;
import java.util.Map;
import java.util.function.Consumer;

/**
 * The touchscreen as a laptop trackpad: one finger moves the pointer, a tap
 * clicks, tap-then-hold drags, two fingers scroll, a two-finger tap
 * right-clicks. Modelled on DeckTrackpad in ui/deck-display.js, except that a
 * double tap is two clicks here (there it sends three).
 * Positions are in dp. No Android classes: android/test.sh runs it on the JVM.
 */
final class Trackpad {
    static final long TAP_TIME = 220; // ms: a touch shorter than this is a tap
    static final long TAP_GAP = 300;  // ms: touching again this soon after a tap drags
    static final double SLOP = 10;    // dp a tap may wander

    private enum Gesture { NONE, MOVE, DRAG, TWO, SCROLL, DONE }

    private final Consumer<String> send;
    private final double speed;
    /** The PC moves its real pointer, so it runs on past this screen's edge. */
    boolean relative;
    /** The picture's size in dp. */
    double w, h;

    private final Map<Integer, double[]> touches = new HashMap<>();
    private Gesture gesture = Gesture.NONE;
    private double atX = 0.5, atY = 0.5, moved, restX, restY;
    private long started, lastTap = Long.MIN_VALUE / 2;
    private int held;

    Trackpad(Consumer<String> send, double speed) {
        this.send = send;
        this.speed = speed;
    }

    private void pointer(int buttons) {
        if (relative) send.accept("{\"t\":\"move\",\"dx\":0,\"dy\":0,\"buttons\":" + buttons + "}");
        else send.accept("{\"t\":\"pointer\",\"x\":" + Wire.num(atX, 5) + ",\"y\":" + Wire.num(atY, 5) + ",\"buttons\":" + buttons + "}");
    }

    void down(int id, double x, double y, long t) {
        touches.put(id, new double[]{x, y});
        if (touches.size() == 1) {
            started = t;
            moved = 0;
            gesture = t - lastTap < TAP_GAP ? Gesture.DRAG : Gesture.MOVE;
            if (gesture == Gesture.DRAG) { held = 1; pointer(1); }
        } else if (touches.size() == 2) {
            if (held != 0) { held = 0; pointer(0); }
            gesture = Gesture.TWO;
            started = t;
            moved = 0;
            restX = restY = 0;
        } else {
            gesture = Gesture.DONE; // three fingers: nothing, and no click when they lift
        }
    }

    void move(int id, double x, double y) {
        double[] p = touches.get(id);
        if (p == null) return;
        double dx = x - p[0], dy = y - p[1];
        if (dx == 0 && dy == 0) return;
        p[0] = x;
        p[1] = y;
        moved += Math.hypot(dx, dy);
        if (touches.size() == 1 && (gesture == Gesture.MOVE || gesture == Gesture.DRAG)) {
            if (w <= 0 || h <= 0) return;
            double fx = dx * speed / w, fy = dy * speed / h;
            if (relative) {
                send.accept("{\"t\":\"move\",\"dx\":" + Wire.num(fx, 6) + ",\"dy\":" + Wire.num(fy, 6) + ",\"buttons\":" + held + "}");
                return;
            }
            atX = Math.min(1, Math.max(0, atX + fx));
            atY = Math.min(1, Math.max(0, atY + fy));
            pointer(held);
        } else if (touches.size() == 2 && (gesture == Gesture.TWO || gesture == Gesture.SCROLL)) {
            // both fingers move together: each counts for half
            if (moved > SLOP) gesture = Gesture.SCROLL;
            if (gesture != Gesture.SCROLL) return;
            restX -= dx / 2;
            restY -= dy / 2;
            long sx = (long) restX, sy = (long) restY;
            if (sx == 0 && sy == 0) return;
            restX -= sx;
            restY -= sy;
            send.accept("{\"t\":\"wheel\",\"dx\":" + sx * 2 + ",\"dy\":" + sy * 2 + "}");
        }
    }

    void up(int id, long t) {
        if (touches.remove(id) == null) return;
        boolean quick = t - started < TAP_TIME && moved < SLOP;
        if (gesture == Gesture.TWO && touches.size() == 1 && quick) {
            pointer(2);
            pointer(0);
            gesture = Gesture.DONE;
        }
        if (!touches.isEmpty()) return;
        if (gesture == Gesture.DRAG) {
            held = 0;
            pointer(0); // after a quick touch, this was a double click's second click
            lastTap = Long.MIN_VALUE / 2;
        } else if (gesture == Gesture.MOVE && quick) {
            pointer(1);
            pointer(0);
            lastTap = t;
        }
        gesture = Gesture.NONE;
    }

    /** Lets go of anything held: mode switched off, touch cancelled, connection lost. */
    void reset() {
        if (held != 0) { held = 0; pointer(0); }
        touches.clear();
        gesture = Gesture.NONE;
        lastTap = Long.MIN_VALUE / 2;
    }
}
