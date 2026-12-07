package io.github.tadagambura.glassdeck;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.wifi.WifiManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

/**
 * Extra Display: this tablet as another monitor of the PC, full screen. Touch
 * goes to the PC as touch, or as a trackpad. A small bar at the top has the
 * trackpad switch, a keyboard and the way out. Leaving the app ends it, so the
 * PC never keeps a monitor nobody can see.
 */
public class DisplayActivity extends Activity implements SurfaceHolder.Callback, DisplayLink.Listener, DisplayDecoder.Listener {
    static final String EXTRA_PC = "pc", EXTRA_PIN = "pin", EXTRA_NAME = "pcName", EXTRA_SCALE = "scale";
    private static final int INK = 0xFFF2F2F3, INK_2 = 0xFFA5A5AD, CARD = 0xF217181B, RAISE = 0xFF26272B, LINE = 0x1CFFFFFF,
            GREEN = 0xFF15976B, RED = 0xFFEF4444;
    private static final int FPS = 60;
    private static final long BAR_MS = 4000, ARM_MS = 3500;

    private final Handler ui = new Handler(Looper.getMainLooper());
    private final DisplayDecoder decoder = new DisplayDecoder(this);
    private final Trackpad pad = new Trackpad(this::send, 1.6);
    private final DisplayKeys keys = new DisplayKeys(this::send);
    private final boolean[] touching = new boolean[10];
    private volatile DisplayLink link;
    private WifiManager.WifiLock wifi;
    private SharedPreferences prefs;
    private String pc, pin, pcName;
    private float density, scale;
    private int picW, picH;
    private boolean begun, live, padOn, armed;

    private FrameLayout root;
    private SurfaceView video;
    private LinearLayout bar, card, board;
    private View handle;
    private TextView padBtn, keysBtn, stopBtn, message, again, close;
    private ProgressBar spinner;
    private final List<TextView> modKeys = new ArrayList<>();

    private final Runnable hideBar = () -> {
        if (board.getVisibility() == View.VISIBLE || !live) return;
        bar.setVisibility(View.GONE);
        handle.setVisibility(View.VISIBLE);
    };
    private final Runnable disarm = this::disarm;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent in = getIntent();
        pc = in.getStringExtra(EXTRA_PC);
        pin = in.getStringExtra(EXTRA_PIN);
        pcName = in.getStringExtra(EXTRA_NAME);
        if (pcName == null || pcName.isEmpty()) pcName = "the PC";
        scale = in.getFloatExtra(EXTRA_SCALE, 0.75f);
        if (pc == null || !(scale >= 0.25f && scale <= 1f)) { finish(); return; }
        prefs = getSharedPreferences("display", MODE_PRIVATE);
        padOn = prefs.getBoolean("trackpad", false);
        density = getResources().getDisplayMetrics().density;
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        getWindow().setBackgroundDrawableResource(android.R.color.black);

        build();
        setContentView(root);
        hideBars();

        WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
        if (wm != null) {
            wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "GlassDeck:display");
            wifi.setReferenceCounted(false);
        }
        status("Starting the display on " + pcName + "…", true); // connects in surfaceCreated
    }

    // ---------------------------------------------------------- lifecycle
    @Override
    protected void onStart() {
        super.onStart();
        if (wifi != null) wifi.acquire();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (wifi != null) wifi.release();
        end();
    }

    @Override
    protected void onDestroy() {
        ui.removeCallbacksAndMessages(null);
        DisplayLink l = link;
        link = null;
        if (l != null) l.stop();
        decoder.close();
        super.onDestroy();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) hideBars();
        else if (root != null) letGo();
    }

    @SuppressWarnings("deprecation")
    private void hideBars() {
        getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_FULLSCREEN
                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
    }

    /** Back closes the keyboard, then asks before ending the display. */
    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (!live) end();
        else if (board.getVisibility() == View.VISIBLE) toggleKeys();
        else stopTap();
    }

    private void connect() {
        DisplayMetrics m = new DisplayMetrics();
        getWindowManager().getDefaultDisplay().getRealMetrics(m);
        int w = Math.max(m.widthPixels, m.heightPixels), h = Math.min(m.widthPixels, m.heightPixels); // always landscape
        status("Starting the display on " + pcName + "…", true);
        try {
            DisplayLink l = new DisplayLink(pc, pin, pcName, even(w * scale), even(h * scale), FPS, this);
            link = l;
            l.begin();
        } catch (IOException e) {
            status("That PC address doesn't work.", false);
        }
    }

    private static int even(float n) { return Math.round(n / 2) * 2; }

    private void end() {
        DisplayLink l = link;
        link = null;
        if (l != null) l.stop();
        if (!isFinishing()) finish();
    }

    private void send(String json) {
        DisplayLink l = link;
        if (l != null) l.send(json);
    }

    // ------------------------------------- from the link's and decoder's threads
    @Override
    public void onStart(boolean relativePointer) { ui.post(() -> pad.relative = relativePointer); }

    @Override
    public void onConfig(int width, int height) {
        decoder.configure(width, height);
        ui.post(() -> {
            picW = width;
            picH = height;
            place();
        });
    }

    @Override
    public void onFrame(boolean key, byte[] buf, int off, int end) { decoder.frame(key, buf, off, end); }

    @Override
    public void onLost() { ui.post(() -> status("Lost the connection. Trying again…", true)); }

    @Override
    public void onEnd(String why) {
        ui.post(() -> {
            link = null;
            status(why, false);
        });
    }

    @Override
    public String stats() { return decoder.stats(); }

    @Override
    public void needKey() { send("{\"t\":\"keyframe\"}"); }

    @Override
    public void onPicture() { ui.post(this::showPicture); }

    @Override
    public void onFailed(String why) {
        DisplayLink l = link;
        link = null;
        if (l != null) l.stop();
        ui.post(() -> status(why, false));
    }

    // ------------------------------------------------------------- surface
    @Override
    public void surfaceCreated(SurfaceHolder h) {
        decoder.setSurface(h.getSurface());
        // only now: a first key frame with nowhere to go would cost the PC an encoder restart
        if (!begun) { begun = true; connect(); }
    }

    @Override
    public void surfaceChanged(SurfaceHolder h, int format, int width, int height) { }

    @Override
    public void surfaceDestroyed(SurfaceHolder h) { decoder.setSurface(null); }

    /** Fits the picture into the screen, whatever size the PC chose, and above the keyboard when that's open. */
    private void place() {
        int w = root.getWidth(), h = root.getHeight();
        boolean typing = board.getVisibility() == View.VISIBLE;
        if (typing) h -= board.getHeight();
        if (w == 0 || h == 0 || picW <= 0 || picH <= 0) return;
        float k = Math.min(w / (float) picW, h / (float) picH);
        FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) video.getLayoutParams();
        int nw = Math.round(picW * k), nh = Math.round(picH * k);
        int at = typing ? Gravity.TOP | Gravity.CENTER_HORIZONTAL : Gravity.CENTER;
        if (lp.width != nw || lp.height != nh || lp.gravity != at) {
            lp.width = nw;
            lp.height = nh;
            lp.gravity = at;
            video.setLayoutParams(lp);
        }
        pad.w = nw / density;
        pad.h = nh / density;
    }

    // --------------------------------------------------------------- touch
    @SuppressLint("ClickableViewAccessibility")
    private boolean onTouch(View v, MotionEvent e) {
        int action = e.getActionMasked(), i = e.getActionIndex();
        if (!live) return true;
        switch (action) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                v.requestUnbufferedDispatch(e);
                down(e, i);
                break;
            case MotionEvent.ACTION_MOVE:
                for (int k = 0; k < e.getPointerCount(); k++) {
                    int id = e.getPointerId(k);
                    if (id >= touching.length || !touching[id]) continue;
                    if (padOn) pad.move(id, e.getX(k) / density, e.getY(k) / density);
                    else touch(id, "move", e.getX(k), e.getY(k));
                }
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP: {
                int id = e.getPointerId(i);
                if (id >= touching.length || !touching[id]) break;
                touching[id] = false;
                if (padOn) pad.up(id, e.getEventTime());
                else touch(id, "up", e.getX(i), e.getY(i));
                break;
            }
            case MotionEvent.ACTION_CANCEL:
                letGo();
                break;
            default:
        }
        return true;
    }

    private void down(MotionEvent e, int i) {
        int id = e.getPointerId(i);
        if (id >= touching.length) return;
        float x = e.getX(i), y = e.getY(i);
        if (padOn) {
            touching[id] = true;
            pad.down(id, x / density, y / density, e.getEventTime());
        } else if (x >= video.getLeft() && x <= video.getRight() && y >= video.getTop() && y <= video.getBottom()) {
            touching[id] = true;
            touch(id, "down", x, y);
        }
    }

    private void touch(int id, String phase, float x, float y) {
        double fx = Math.min(1, Math.max(0, (x - video.getLeft()) / Math.max(1, video.getWidth())));
        double fy = Math.min(1, Math.max(0, (y - video.getTop()) / Math.max(1, video.getHeight())));
        send("{\"t\":\"touch\",\"id\":" + id + ",\"phase\":\"" + phase + "\",\"x\":" + Wire.num(fx, 5) + ",\"y\":" + Wire.num(fy, 5) + "}");
    }

    /** Nothing stays pressed on the PC when the touch can't be followed any more. */
    private void letGo() {
        for (int id = 0; id < touching.length; id++) {
            if (touching[id] && !padOn) send("{\"t\":\"touch\",\"id\":" + id + ",\"phase\":\"cancel\",\"x\":0,\"y\":0}");
            touching[id] = false;
        }
        pad.reset();
    }

    // -------------------------------------------------------------- states
    private void status(String text, boolean busy) {
        letGo();
        live = false;
        if (board.getVisibility() == View.VISIBLE) toggleKeys();
        bar.setVisibility(View.GONE);
        handle.setVisibility(View.GONE);
        message.setText(text);
        spinner.setVisibility(busy ? View.VISIBLE : View.GONE);
        again.setVisibility(busy ? View.GONE : View.VISIBLE);
        close.setText(busy ? "Cancel" : "Close");
        card.setVisibility(View.VISIBLE);
    }

    private void showPicture() {
        if (link == null || live) return;
        live = true;
        card.setVisibility(View.GONE);
        showBar();
    }

    private void showBar() {
        handle.setVisibility(View.GONE);
        bar.setVisibility(View.VISIBLE);
        ui.removeCallbacks(hideBar);
        ui.postDelayed(hideBar, BAR_MS);
    }

    /** Two taps, like Close all on the Displays page: the first asks, the second does it. */
    private void stopTap() {
        if (armed) { end(); return; }
        armed = true;
        showBar();
        stopBtn.setText("Tap again to stop");
        paint(stopBtn, RED, 10);
        ui.postDelayed(disarm, ARM_MS);
    }

    private void disarm() {
        ui.removeCallbacks(disarm);
        armed = false;
        stopBtn.setText("Stop");
        paint(stopBtn, RAISE, 10);
    }

    private void togglePad() {
        letGo();
        padOn = !padOn;
        prefs.edit().putBoolean("trackpad", padOn).apply();
        paint(padBtn, padOn ? GREEN : RAISE, 10);
        showBar();
    }

    private void toggleKeys() {
        boolean show = board.getVisibility() != View.VISIBLE;
        board.setVisibility(show ? View.VISIBLE : View.GONE);
        if (!show) { keys.clear(); markMods(); }
        letGo();
        board.post(this::place); // once the keyboard has its height
        paint(keysBtn, show ? GREEN : RAISE, 10);
        showBar();
    }

    // --------------------------------------------------------------- views
    private int dp(float v) { return Math.round(v * density); }

    private GradientDrawable shape(int color, float radius) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radius));
        d.setStroke(Math.max(1, dp(1)), LINE);
        return d;
    }

    private void paint(View v, int color, float radius) { v.setBackground(shape(color, radius)); }

    private TextView text(String s, float size, int color, boolean bold) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(TypedValue.COMPLEX_UNIT_DIP, size);
        t.setTextColor(color);
        t.setGravity(Gravity.CENTER);
        if (bold) t.setTypeface(Typeface.create("sans-serif-medium", Typeface.BOLD));
        return t;
    }

    private TextView button(String label, int color, Runnable tap) {
        TextView b = text(label, 14, INK, true);
        paint(b, color, 10);
        b.setPadding(dp(18), 0, dp(18), 0);
        b.setMinHeight(dp(44));
        b.setSingleLine(true);
        b.setOnClickListener(v -> tap.run());
        return b;
    }

    @SuppressLint("ClickableViewAccessibility")
    private void build() {
        int wrap = ViewGroup.LayoutParams.WRAP_CONTENT, match = ViewGroup.LayoutParams.MATCH_PARENT;
        root = new FrameLayout(this);
        root.setOnTouchListener(this::onTouch);
        root.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> { if (r - l != or - ol || b - t != ob - ot) ui.post(this::place); });

        video = new SurfaceView(this);
        video.getHolder().addCallback(this);
        root.addView(video, new FrameLayout.LayoutParams(match, match, Gravity.CENTER));

        // the bar, and the small handle it folds into
        bar = new LinearLayout(this);
        bar.setPadding(dp(8), dp(8), dp(8), dp(8));
        bar.setClickable(true);
        paint(bar, CARD, 14);
        padBtn = button("Trackpad", padOn ? GREEN : RAISE, this::togglePad);
        keysBtn = button("Keyboard", RAISE, this::toggleKeys);
        stopBtn = button("Stop", RAISE, this::stopTap);
        for (View b : new View[]{padBtn, keysBtn, stopBtn}) {
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(wrap, dp(44));
            if (b != padBtn) lp.leftMargin = dp(8);
            bar.addView(b, lp);
        }
        FrameLayout.LayoutParams top = new FrameLayout.LayoutParams(wrap, wrap, Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        top.topMargin = dp(10);
        root.addView(bar, top);

        FrameLayout grip = new FrameLayout(this);
        View line = new View(this);
        GradientDrawable pill = shape(0xCCA5A5AD, 3);
        pill.setStroke(Math.max(1, dp(1)), 0x80000000); // so it shows on white windows too
        line.setBackground(pill);
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(dp(56), dp(6), Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        lp.topMargin = dp(6);
        grip.addView(line, lp);
        grip.setContentDescription("Show Trackpad, Keyboard and Stop");
        grip.setOnClickListener(v -> showBar());
        handle = grip;
        root.addView(handle, new FrameLayout.LayoutParams(dp(96), dp(30), Gravity.TOP | Gravity.CENTER_HORIZONTAL));

        board = keyboard();
        board.setVisibility(View.GONE);
        root.addView(board, new FrameLayout.LayoutParams(match, wrap, Gravity.BOTTOM));

        card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        card.setPadding(dp(28), dp(24), dp(28), dp(20));
        card.setClickable(true);
        paint(card, CARD, 14);
        spinner = new ProgressBar(this);
        spinner.getIndeterminateDrawable().setTint(INK_2);
        card.addView(spinner, new LinearLayout.LayoutParams(dp(34), dp(34)));
        message = text("", 16, INK, false);
        message.setPadding(0, dp(14), 0, dp(20));
        card.addView(message, new LinearLayout.LayoutParams(match, wrap));
        LinearLayout row = new LinearLayout(this);
        close = button("Cancel", RAISE, this::end);
        again = button("Start again", GREEN, this::connect);
        row.addView(close, new LinearLayout.LayoutParams(wrap, dp(44)));
        LinearLayout.LayoutParams ag = new LinearLayout.LayoutParams(wrap, dp(44));
        ag.leftMargin = dp(10);
        row.addView(again, ag);
        card.addView(row, new LinearLayout.LayoutParams(wrap, wrap));
        root.addView(card, new FrameLayout.LayoutParams(dp(420), wrap, Gravity.CENTER));
    }

    private LinearLayout keyboard() {
        LinearLayout b = new LinearLayout(this);
        b.setOrientation(LinearLayout.VERTICAL);
        b.setPadding(dp(8), dp(8), dp(8), dp(8));
        b.setClickable(true);
        b.setBackgroundColor(CARD);
        LinearLayout first = new LinearLayout(this);
        for (DisplayKeys.Key k : DisplayKeys.MODS) {
            TextView t = cap(first, k.label, 1, 13);
            t.setTag(k.code);
            t.setOnClickListener(v -> { keys.tapMod(k.code); markMods(); });
            modKeys.add(t);
        }
        for (int i = 0; i < DisplayKeys.SHORTCUTS.length; i++) {
            final int n = i;
            cap(first, DisplayKeys.SHORTCUT_NAMES[i], 1.5f, 13).setOnClickListener(v -> keys.shortcut(n));
        }
        b.addView(first, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(44)));
        for (DisplayKeys.Key[] r : DisplayKeys.ROWS) {
            LinearLayout row = new LinearLayout(this);
            for (DisplayKeys.Key k : r) typeKey(cap(row, k.label, k.width, 17), k.code);
            b.addView(row, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(50)));
        }
        return b;
    }

    private TextView cap(LinearLayout row, String label, float width, float size) {
        TextView t = text(label, size, INK, true);
        t.setSingleLine(true);
        paint(t, RAISE, 8);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, width);
        lp.setMargins(dp(2), dp(2), dp(2), dp(2));
        row.addView(t, lp);
        return t;
    }

    /** Types on finger-down, as keyboards do, and repeats the keys that should. */
    @SuppressLint("ClickableViewAccessibility")
    private void typeKey(TextView t, int code) {
        Runnable repeat = new Runnable() {
            @Override
            public void run() {
                keys.press(code);
                ui.postDelayed(this, 45);
            }
        };
        t.setOnTouchListener((v, e) -> {
            int a = e.getActionMasked();
            if (a == MotionEvent.ACTION_DOWN) {
                paint(t, 0xFF3A3B40, 8);
                keys.press(code);
                markMods();
                if (DisplayKeys.repeats(code)) ui.postDelayed(repeat, 400);
            } else if (a == MotionEvent.ACTION_UP || a == MotionEvent.ACTION_CANCEL) {
                paint(t, RAISE, 8);
                ui.removeCallbacks(repeat);
            }
            return true;
        });
    }

    private void markMods() {
        for (TextView t : modKeys) {
            int code = (int) t.getTag();
            paint(t, keys.isOn(code) ? GREEN : RAISE, 8);
            t.setPaintFlags(keys.isLocked(code) ? t.getPaintFlags() | android.graphics.Paint.UNDERLINE_TEXT_FLAG : t.getPaintFlags() & ~android.graphics.Paint.UNDERLINE_TEXT_FLAG);
        }
    }
}
