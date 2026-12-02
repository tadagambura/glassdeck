package io.github.tadagambura.glassdeck;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.webkit.CookieManager;
import android.webkit.URLUtil;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * A small browser for sound websites. When he taps a sound's download link,
 * the file is fetched here (with the site's cookies) and sent straight to the
 * PC's soundboard instead of being saved on the tablet.
 */
public class BrowseActivity extends Activity {
    static final String EXTRA_URL = "url", EXTRA_PC = "pc", EXTRA_PIN = "pin", EXTRA_NAME = "pcName";
    private static final int MAX = 8 * 1024 * 1024;
    private static final Pattern AUDIO = Pattern.compile("\\.(mp3|wav|m4a|wma|ogg)$", Pattern.CASE_INSENSITIVE);

    private WebView web;
    private TextView title;
    private String pc, pin, pcName;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Intent in = getIntent();
        pc = in.getStringExtra(EXTRA_PC);
        pin = in.getStringExtra(EXTRA_PIN);
        pcName = in.getStringExtra(EXTRA_NAME);
        if (pcName == null || pcName.isEmpty()) pcName = "the PC";

        Window w = getWindow();
        w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        w.setStatusBarColor(0xFF111317);
        w.setNavigationBarColor(0xFF111317);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xFF111317);

        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        int pad = dp(12);
        bar.setPadding(pad, dp(8), pad, dp(8));

        Button back = button("‹");
        back.setOnClickListener(v -> { if (web.canGoBack()) web.goBack(); });
        bar.addView(back, new LinearLayout.LayoutParams(dp(52), dp(44)));

        title = new TextView(this);
        title.setTextColor(0xFFC6C5D7);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        title.setSingleLine(true);
        title.setEllipsize(android.text.TextUtils.TruncateAt.END);
        title.setPadding(dp(12), 0, dp(12), 0);
        title.setText("Tap Download on a sound to add it to " + pcName);
        bar.addView(title, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));

        Button done = button("Done");
        done.setTextColor(Color.WHITE);
        done.getBackground().setTint(0xFF5865F2);
        done.setOnClickListener(v -> finish());
        bar.addView(done, new LinearLayout.LayoutParams(dp(110), dp(44)));
        root.addView(bar, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        web = new WebView(this);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setSupportMultipleWindows(false);
        s.setMediaPlaybackRequiresUserGesture(true);
        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, true);

        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest req) {
                Uri u = req.getUrl();
                String scheme = u.getScheme();
                if (!"http".equals(scheme) && !"https".equals(scheme)) return true; // no app links, no intents
                String path = u.getPath() == null ? "" : u.getPath();
                if (AUDIO.matcher(path).find()) { send(u.toString(), null, null); return true; }
                return false;
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                if (!sending) title.setText("Tap Download on a sound to add it to " + pcName);
            }
        });
        web.setDownloadListener((url, ua, disposition, mime, length) -> send(url, disposition, mime));

        root.addView(web, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        setContentView(root);

        String url = in.getStringExtra(EXTRA_URL);
        if (url != null && (url.startsWith("https://") || url.startsWith("http://"))) web.loadUrl(url);
        else finish();
    }

    private volatile boolean sending = false;

    /** Fetches the sound with the site's cookies, then hands the bytes to the PC. */
    private void send(final String url, final String disposition, final String mime) {
        if (sending) { toast("Still sending the last one…"); return; }
        sending = true;
        final String name = soundName(url, disposition, mime);
        title.setText("Sending “" + name + "” to " + pcName + "…");
        final String ua = web.getSettings().getUserAgentString();
        final String cookies = CookieManager.getInstance().getCookie(url);
        new Thread(() -> {
            String msg;
            try {
                byte[] data = fetch(url, ua, cookies);
                msg = upload(data, name);
            } catch (Exception e) {
                msg = e.getMessage() == null ? "Couldn't add that sound." : e.getMessage();
            }
            final String m = msg;
            runOnUiThread(() -> {
                sending = false;
                title.setText(m);
                toast(m);
            });
        }).start();
    }

    private static byte[] fetch(String url, String ua, String cookies) throws Exception {
        HttpURLConnection c = (HttpURLConnection) new URL(url).openConnection();
        c.setConnectTimeout(15000);
        c.setReadTimeout(20000);
        c.setInstanceFollowRedirects(true);
        if (ua != null) c.setRequestProperty("User-Agent", ua);
        if (cookies != null) c.setRequestProperty("Cookie", cookies);
        int code = c.getResponseCode();
        if (code / 100 != 2) throw new Exception("The site answered " + code + ".");
        if (c.getContentLength() > MAX) throw new Exception("That sound is over 8 MB.");
        try (InputStream is = c.getInputStream(); ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buf = new byte[65536];
            int r;
            while ((r = is.read(buf)) > 0) {
                out.write(buf, 0, r);
                if (out.size() > MAX) throw new Exception("That sound is over 8 MB.");
            }
            return out.toByteArray();
        } finally {
            c.disconnect();
        }
    }

    private String upload(byte[] data, String name) throws Exception {
        URL u = new URL(pc + "/sound/upload?name=" + URLEncoder.encode(name, "UTF-8").replace("+", "%20"));
        HttpURLConnection c = (HttpURLConnection) u.openConnection();
        c.setConnectTimeout(6000);
        c.setReadTimeout(20000);
        c.setRequestMethod("POST");
        c.setDoOutput(true);
        c.setFixedLengthStreamingMode(data.length);
        c.setRequestProperty("Content-Type", "application/octet-stream");
        c.setRequestProperty("X-Deck-Pin", pin == null ? "" : pin);
        try (OutputStream os = c.getOutputStream()) { os.write(data); }
        int code = c.getResponseCode();
        InputStream is = code / 100 == 2 ? c.getInputStream() : c.getErrorStream();
        String body = "";
        if (is != null) {
            try (InputStream in = is; ByteArrayOutputStream out = new ByteArrayOutputStream()) {
                byte[] buf = new byte[4096];
                int r;
                while ((r = in.read(buf)) > 0) out.write(buf, 0, r);
                body = out.toString("UTF-8");
            }
        }
        c.disconnect();
        String text = jsonString(body, code / 100 == 2 ? "message" : "error");
        if (code / 100 != 2) throw new Exception(text != null ? text : "The PC answered " + code + ".");
        return text != null ? text + " ✓" : "Added ✓";
    }

    /** Good enough for {"message":"..."} from our own server. */
    private static String jsonString(String json, String key) {
        Matcher m = Pattern.compile("\"" + key + "\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\"").matcher(json);
        if (!m.find()) return null;
        return m.group(1).replace("\\\"", "\"").replace("\\/", "/").replace("\\\\", "\\");
    }

    private static String soundName(String url, String disposition, String mime) {
        String n = URLUtil.guessFileName(url, disposition, mime);
        try { n = URLDecoder.decode(n, "UTF-8"); } catch (Exception ignored) { }
        n = n.replaceAll("(?i)\\.(mp3|wav|m4a|wma|ogg|bin)$", "").replace('_', ' ').replace('-', ' ').trim();
        return n.isEmpty() ? "Sound" : n;
    }

    private Button button(String text) {
        Button b = new Button(this);
        b.setText(text);
        b.setAllCaps(false);
        b.setTextColor(0xFFE3E2E8);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        b.setPadding(0, 0, 0, 0);
        b.getBackground().setTint(0xFF282A2E);
        return b;
    }

    private void toast(String m) { Toast.makeText(this, m, Toast.LENGTH_SHORT).show(); }

    private int dp(int v) {
        return (int) TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, getResources().getDisplayMetrics());
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (web.canGoBack()) web.goBack();
        else finish();
    }

    @Override
    protected void onDestroy() {
        if (web != null) { web.stopLoading(); web.destroy(); }
        super.onDestroy();
    }
}
