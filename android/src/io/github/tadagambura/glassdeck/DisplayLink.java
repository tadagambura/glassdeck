package io.github.tadagambura.glassdeck;

import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.URL;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/**
 * Extra Display's connection to the PC: asks for a display over HTTP, opens
 * the stream, and after a drop asks again (the PC keeps the monitor for 10 s,
 * so windows stay where they were). Everything runs on its own threads, and
 * the listener is called on them. No Android classes: android/test.sh runs it
 * on the JVM against dev/fake-display.mjs.
 */
final class DisplayLink {
    interface Listener {
        /** Connected: whether the PC moves its real pointer (trackpad mode). */
        void onStart(boolean relativePointer);

        /** The picture's size; a key frame follows. */
        void onConfig(int width, int height);

        /** H.264, Annex-B. The buffer is only valid during the call. */
        void onFrame(boolean key, byte[] buf, int off, int end);

        /** The picture was there and the connection dropped; trying again. */
        void onLost();

        /** Over, and why, in words for the screen. Not called after stop(). */
        void onEnd(String why);

        /** The stats message, sent every 2 s. */
        String stats();
    }

    static final int STATS_MS = 2000;
    /** The PC sends a frame at least every 2 s, so this much silence means it's gone. */
    int silentMs = 10000;
    /** How long to keep trying after a drop, and to wait for the first picture. */
    int giveUpMs = 45000;
    int retryMs = 1000;

    private static final int QUEUE_MAX = 400;
    private static final int TRIES_WITHOUT_PICTURE = 3;

    private final String base, host, pin, pcName, start;
    private final Listener on;
    private final LinkedBlockingQueue<String> out = new LinkedBlockingQueue<>();
    private final Object lock = new Object();
    private Socket sock;             // guarded by lock
    private boolean stopped;         // guarded by lock
    private volatile boolean open;   // messages go out only while a stream is open

    /** base: "http://192.168.1.20:8787" */
    DisplayLink(String base, String pin, String pcName, int width, int height, int fps, Listener on) throws IOException {
        this.base = base.replaceAll("/+$", "");
        this.host = new URL(base).getHost();
        this.pin = pin == null ? "" : pin;
        this.pcName = pcName;
        this.start = "{\"op\":\"start\",\"width\":" + width + ",\"height\":" + height + ",\"fps\":" + fps + "}";
        this.on = on;
    }

    void begin() { new Thread(this::run, "display-link").start(); }

    /** Ends it from the tablet's side, and has the PC remove the monitor now. */
    void stop() {
        synchronized (lock) {
            if (stopped) return;
            stopped = true;
            close(sock);
            lock.notifyAll();
        }
    }

    /** Queues a message. Motion may be skipped when the link is stuck; presses and releases never. */
    void send(String json) {
        if (!open) return;
        boolean motion = json.contains("\"phase\":\"move\"") || json.startsWith("{\"t\":\"move\"") && !json.contains("\"dx\":0,\"dy\":0,");
        if (motion && out.size() > QUEUE_MAX) return;
        out.offer(json);
    }

    private boolean isStopped() { synchronized (lock) { return stopped; } }

    private void run() {
        String why = null;
        boolean tellPc = true;
        long lostAt = 0;       // when the picture was last lost; 0 before the first one
        int noPicture = 0;     // tries in a row that brought none
        long began = now();
        while (why == null && !isStopped()) {
            String reply;
            try {
                reply = post(start, 20000);
            } catch (Refused e) {
                why = e.getMessage();
                tellPc = false;
                break;
            } catch (IOException e) {
                if (isStopped()) break;
                if (lostAt == 0) why = "Can't reach " + pcName + ". Is it on and on the same Wi-Fi?";
                else if (now() - lostAt > giveUpMs) why = "Lost the connection to " + pcName + ".";
                else pause();
                continue;
            }
            if (isStopped()) break;
            boolean[] picture = {false}, reached = {false};
            try {
                why = stream(reply, picture, reached);
                tellPc = false;
                break;
            } catch (IOException e) {
                if (isStopped()) break;
            }
            noPicture++;
            if (picture[0]) {
                noPicture = 0;
                lostAt = now();
            } else if (lostAt == 0 && reached[0]) {
                // Windows may need a while to add the monitor
                if (now() - began > giveUpMs) {
                    why = pcName + " is connected, but sends no picture. Try again, or restart the PC.";
                    break;
                }
            } else if (noPicture >= TRIES_WITHOUT_PICTURE && lostAt == 0) {
                why = pcName + " answers, but no picture arrives. Its firewall may be blocking GlassDeck's port " + Wire.number(reply, "port", 8789) + ".";
                break;
            } else if (lostAt != 0 && now() - lostAt > giveUpMs) {
                why = "Lost the connection to " + pcName + ".";
                break;
            }
            if (lostAt != 0) on.onLost();
            pause();
        }
        // also when a start was still on its way as stop() came
        if (tellPc && (isStopped() || noPicture > 0)) try { post("{\"op\":\"stop\"}", 5000); } catch (IOException e) { /* the PC removes it by itself */ }
        if (!isStopped()) on.onEnd(why);
    }

    private static long now() { return System.nanoTime() / 1000000; }

    private void pause() {
        synchronized (lock) {
            long until = now() + retryMs;
            try {
                for (long left = retryMs; left > 0 && !stopped; left = until - now()) lock.wait(left);
            } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
        }
    }

    /** Shows the stream until the PC says bye; returns its reason. Throws when the connection drops. */
    private String stream(String reply, boolean[] picture, boolean[] reached) throws IOException {
        String token = Wire.field(reply, "token");
        if (token == null) throw new IOException("no token");
        Socket s = new Socket();
        Thread writer = null;
        synchronized (lock) {
            if (stopped) throw new IOException("stopped");
            sock = s;
        }
        try {
            s.setTcpNoDelay(true);
            s.setReceiveBufferSize(512 * 1024); // a key frame or two; more would only add delay
            s.setSoTimeout(silentMs);
            s.connect(new InetSocketAddress(host, Wire.number(reply, "port", 8789)), 5000);
            reached[0] = true;
            OutputStream to = s.getOutputStream();
            to.write(("{\"token\":\"" + token + "\"}\n").getBytes(StandardCharsets.UTF_8));
            out.clear();
            open = true;
            writer = new Thread(() -> write(s, to), "display-input");
            writer.start();
            on.onStart("true".equals(Wire.field(reply, "relative_pointer")));
            DataInputStream in = new DataInputStream(new BufferedInputStream(s.getInputStream(), 64 * 1024));
            Wire.In m = new Wire.In();
            while (true) {
                m.read(in);
                switch (m.type()) {
                    case Wire.CONFIG:
                        on.onConfig(Wire.number(m.text(), "width", 0), Wire.number(m.text(), "height", 0));
                        break;
                    case Wire.KEY:
                    case Wire.DELTA:
                        if (m.len <= Wire.FRAME_HEAD) break;
                        picture[0] = true;
                        on.onFrame(m.type() == Wire.KEY, m.buf, Wire.FRAME_HEAD, m.len);
                        break;
                    case Wire.BYE: {
                        String why = Wire.field(m.text(), "reason");
                        return why == null || why.isEmpty() ? pcName + " ended the display." : why;
                    }
                    default: // a newer PC: ignore what we don't know
                }
            }
        } finally {
            open = false;
            close(s);
            if (writer != null) writer.interrupt();
        }
    }

    private void write(Socket s, OutputStream to) {
        long nextStats = now() + STATS_MS;
        try {
            while (!s.isClosed()) {
                String m = out.poll(Math.max(0, nextStats - now()), TimeUnit.MILLISECONDS);
                if (now() >= nextStats) {
                    put(to, on.stats());
                    nextStats = now() + STATS_MS;
                }
                if (m != null) put(to, m);
            }
        } catch (IOException | InterruptedException e) {
            close(s); // the reader notices and tries again
        }
    }

    private static void put(OutputStream to, String json) throws IOException {
        byte[] b = json.getBytes(StandardCharsets.UTF_8);
        to.write(ByteBuffer.allocate(4 + b.length).putInt(b.length).put(b).array());
    }

    private static void close(Socket s) {
        if (s != null) try { s.close(); } catch (IOException e) { /* closed is closed */ }
    }

    /** The PC answered, with a no. */
    private static final class Refused extends IOException {
        Refused(String why) { super(why); }
    }

    private String post(String body, int timeout) throws IOException {
        HttpURLConnection c = (HttpURLConnection) new URL(base + "/display").openConnection();
        try {
            c.setConnectTimeout(4000);
            c.setReadTimeout(timeout);
            c.setRequestMethod("POST");
            c.setDoOutput(true);
            c.setRequestProperty("Content-Type", "application/json");
            c.setRequestProperty("X-Deck-Pin", pin);
            byte[] b = body.getBytes(StandardCharsets.UTF_8);
            c.setFixedLengthStreamingMode(b.length);
            try (OutputStream o = c.getOutputStream()) { o.write(b); }
            int status = c.getResponseCode();
            String text = all(status < 400 ? c.getInputStream() : c.getErrorStream());
            if (status < 400) return text;
            String why = Wire.field(text, "error");
            if (status == 401) why = "The PIN changed. Open GlassDeck's settings and enter the new one.";
            else if (status == 404) why = pcName + " needs a newer GlassDeck for this.";
            throw new Refused(why == null ? pcName + " couldn't start the display." : why);
        } finally {
            c.disconnect();
        }
    }

    private static String all(InputStream in) throws IOException {
        if (in == null) return "";
        ByteArrayOutputStream o = new ByteArrayOutputStream();
        byte[] b = new byte[4096];
        for (int n; (n = in.read(b)) > 0 && o.size() < 65536; ) o.write(b, 0, n);
        return o.toString("UTF-8");
    }
}
