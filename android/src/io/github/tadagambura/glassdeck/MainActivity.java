package io.github.tadagambura.glassdeck;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.util.Collections;

/** Full-screen, always-on host for the GlassDeck UI (assets/index.html). */
public class MainActivity extends Activity {
    private WebView web;
    private ValueCallback<Uri[]> filePick;
    private static final int PICK_FILE = 7;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Window w = getWindow();
        w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        w.setStatusBarColor(0xFF07071A);
        w.setNavigationBarColor(0xFF07071A);

        web = new WebView(this);
        web.setBackgroundColor(0xFF07071A);
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        web.setVerticalScrollBarEnabled(false);
        web.setHorizontalScrollBarEnabled(false);

        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(true);
        s.setTextZoom(100);
        s.setMediaPlaybackRequiresUserGesture(true);

        web.addJavascriptInterface(new Bridge(), "Native");
        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest req) {
                Uri u = req.getUrl();
                if ("file".equals(u.getScheme())) return false;
                try { startActivity(new Intent(Intent.ACTION_VIEW, u)); } catch (Exception ignored) { }
                return true;
            }
        });

        // <input type="file"> (adding sounds from the tablet)
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> cb, FileChooserParams params) {
                if (filePick != null) filePick.onReceiveValue(null);
                filePick = cb;
                Intent i = new Intent(Intent.ACTION_GET_CONTENT);
                i.addCategory(Intent.CATEGORY_OPENABLE);
                i.setType("audio/*");
                i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                try {
                    startActivityForResult(Intent.createChooser(i, "Pick sounds"), PICK_FILE);
                } catch (Exception e) {
                    filePick = null;
                    return false;
                }
                return true;
            }
        });

        setContentView(web);
        if (state != null) web.restoreState(state);
        else web.loadUrl("file:///android_asset/index.html");
        hideBars();
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK_FILE || filePick == null) return;
        Uri[] picked = null;
        if (result == RESULT_OK && data != null) {
            if (data.getClipData() != null) {
                picked = new Uri[data.getClipData().getItemCount()];
                for (int i = 0; i < picked.length; i++) picked[i] = data.getClipData().getItemAt(i).getUri();
            } else if (data.getData() != null) {
                picked = new Uri[]{data.getData()};
            }
        }
        filePick.onReceiveValue(picked);
        filePick = null;
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        web.saveState(out);
    }

    @Override
    protected void onResume() {
        super.onResume();
        hideBars();
        web.onResume();
        web.evaluateJavascript("window.GlassDeck && GlassDeck.resume(); window.GlassDeckSound && GlassDeckSound.refresh()", null);
    }

    @Override
    protected void onPause() {
        web.onPause();
        super.onPause();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) hideBars();
    }

    @SuppressWarnings("deprecation")
    private void hideBars() {
        getWindow().getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        // Let the page close a menu or sheet first; otherwise go home.
        web.evaluateJavascript("!!(window.GlassDeck && GlassDeck.back())", v -> {
            if (!"true".equals(v)) moveTaskToBack(true);
        });
    }

    /** Things the page can ask of the tablet, as window.Native. */
    final class Bridge {
        @JavascriptInterface
        public String version() {
            return "android";
        }

        @JavascriptInterface
        @SuppressWarnings("deprecation")
        public void vibrate(int ms) {
            Vibrator v = (Vibrator) getSystemService(VIBRATOR_SERVICE);
            if (v == null || !v.hasVibrator()) return;
            v.vibrate(VibrationEffect.createOneShot(Math.max(1, Math.min(ms, 200)), VibrationEffect.DEFAULT_AMPLITUDE));
        }

        @JavascriptInterface
        public boolean isInstalled(String pkg) {
            if (pkg == null || pkg.isEmpty()) return false;
            return getPackageManager().getLaunchIntentForPackage(pkg) != null;
        }

        @JavascriptInterface
        public boolean launchApp(String pkg) {
            if (pkg == null || pkg.isEmpty()) return false;
            Intent i = getPackageManager().getLaunchIntentForPackage(pkg);
            if (i == null) return false;
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(i);
            return true;
        }

        /** The tablet's own Wi-Fi IPv4 address, so the page can search its subnet. */
        @JavascriptInterface
        public String localIp() {
            try {
                for (NetworkInterface ni : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                    if (!ni.isUp() || ni.isLoopback()) continue;
                    for (InetAddress a : Collections.list(ni.getInetAddresses())) {
                        if (a instanceof Inet4Address && a.isSiteLocalAddress()) return a.getHostAddress();
                    }
                }
            } catch (Exception ignored) { }
            return "";
        }

        /** Wake-on-LAN magic packet to the PC's MAC (aa:bb:cc:dd:ee:ff). */
        @JavascriptInterface
        public boolean wake(String mac) {
            final byte[] m = parseMac(mac);
            if (m == null) return false;
            new Thread(() -> {
                byte[] p = new byte[102];
                for (int i = 0; i < 6; i++) p[i] = (byte) 0xFF;
                for (int i = 6; i < p.length; i += 6) System.arraycopy(m, 0, p, i, 6);
                try (DatagramSocket sock = new DatagramSocket()) {
                    sock.setBroadcast(true);
                    for (InetAddress to : broadcastTargets()) {
                        for (int port : new int[]{9, 7}) {
                            for (int k = 0; k < 3; k++) sock.send(new DatagramPacket(p, p.length, to, port));
                        }
                    }
                } catch (Exception ignored) { }
            }).start();
            return true;
        }

        /** Opens a sound website; its downloads go to the PC at pcBase with this PIN. */
        @JavascriptInterface
        public void browse(String url, String pcBase, String pin, String pcName) {
            if (url == null || !(url.startsWith("https://") || url.startsWith("http://"))) return;
            if (pcBase == null || !pcBase.startsWith("http://")) return;
            Intent i = new Intent(MainActivity.this, BrowseActivity.class);
            i.putExtra(BrowseActivity.EXTRA_URL, url);
            i.putExtra(BrowseActivity.EXTRA_PC, pcBase);
            i.putExtra(BrowseActivity.EXTRA_PIN, pin);
            i.putExtra(BrowseActivity.EXTRA_NAME, pcName);
            runOnUiThread(() -> startActivity(i));
        }

        /** Extra Display: this tablet as another monitor of the PC. scale: the part of the tablet's own resolution to use. */
        @JavascriptInterface
        public void extraDisplay(String pcBase, String pin, String pcName, double scale) {
            if (pcBase == null || !pcBase.startsWith("http://")) return;
            Intent i = new Intent(MainActivity.this, DisplayActivity.class);
            i.putExtra(DisplayActivity.EXTRA_PC, pcBase);
            i.putExtra(DisplayActivity.EXTRA_PIN, pin);
            i.putExtra(DisplayActivity.EXTRA_NAME, pcName);
            i.putExtra(DisplayActivity.EXTRA_SCALE, (float) scale);
            runOnUiThread(() -> startActivity(i));
        }

        @JavascriptInterface
        public void setDim(final boolean dim) {
            runOnUiThread(() -> {
                WindowManager.LayoutParams lp = getWindow().getAttributes();
                lp.screenBrightness = dim ? 0.02f : WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE;
                getWindow().setAttributes(lp);
            });
        }
    }

    private static byte[] parseMac(String mac) {
        if (mac == null) return null;
        String hex = mac.replaceAll("[^0-9A-Fa-f]", "");
        if (hex.length() != 12) return null;
        byte[] b = new byte[6];
        for (int i = 0; i < 6; i++) b[i] = (byte) Integer.parseInt(hex.substring(i * 2, i * 2 + 2), 16);
        return b;
    }

    private static java.util.List<InetAddress> broadcastTargets() {
        java.util.List<InetAddress> out = new java.util.ArrayList<>();
        try {
            out.add(InetAddress.getByName("255.255.255.255"));
            for (NetworkInterface ni : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                if (!ni.isUp() || ni.isLoopback()) continue;
                for (InterfaceAddress ia : ni.getInterfaceAddresses()) {
                    if (ia.getBroadcast() != null) out.add(ia.getBroadcast());
                }
            }
        } catch (Exception ignored) { }
        return out;
    }
}
