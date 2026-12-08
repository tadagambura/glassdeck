package io.github.tadagambura.glassdeck;

import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Predicate;

/**
 * The tablet's own connection, trackpad and keyboard code against the real PC
 * server, on Windows (the pc-display job in ci.yml). What Windows receives is
 * read from the log of dev/input-window.ps1. Only the decoder is left out.
 *   java ... MeetTest [pin] [log]
 */
public final class MeetTest {
    private static final String PC = "http://127.0.0.1:8787";
    private static final BlockingQueue<String> events = new LinkedBlockingQueue<>();
    private static final AtomicInteger frames = new AtomicInteger();
    private static Path log;
    private static int mark;

    private static void ok(boolean good, String what) {
        if (!good) throw new AssertionError("FAILED: " + what);
        System.out.println("ok: " + what);
    }

    public static void main(String[] args) {
        int code = 0;
        try {
            log = Paths.get(args[1]);
            run(args[0]);
            System.out.println("The tablet's code and the PC server work together");
        } catch (Throwable e) {
            System.out.println(e.getMessage() == null ? e.toString() : e.getMessage());
            code = 1;
        }
        System.exit(code);
    }

    // ------------------------------------------------- between the two
    /** Passes everything on, until it's told to cut the line or to freeze it like lost Wi-Fi. */
    private static final class Relay {
        final ServerSocket door = new ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"));
        final HttpServer http = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        final List<Socket> socks = Collections.synchronizedList(new ArrayList<>());
        final String base = "http://127.0.0.1:" + http.getAddress().getPort();
        volatile boolean down;                       // no new requests or connections either
        private volatile boolean[] frozen = {false}; // each connection keeps the one it started with

        Relay() throws IOException {
            http.createContext("/display", x -> {
                byte[] ask = x.getRequestBody().readAllBytes();
                if (down) { x.close(); return; }
                HttpURLConnection c = (HttpURLConnection) new URL(PC + "/display").openConnection();
                c.setRequestMethod("POST");
                c.setDoOutput(true);
                c.setRequestProperty("Content-Type", "application/json");
                c.setRequestProperty("X-Deck-Pin", x.getRequestHeaders().getFirst("X-Deck-Pin"));
                try (OutputStream o = c.getOutputStream()) { o.write(ask); }
                int status = c.getResponseCode();
                String text;
                try (InputStream in = status < 400 ? c.getInputStream() : c.getErrorStream()) { text = new String(in.readAllBytes(), StandardCharsets.UTF_8); }
                System.out.println("   " + new String(ask, StandardCharsets.UTF_8) + " -> " + status + (status < 400 ? "" : " " + text));
                byte[] b = text.replaceAll("(\"port\"\\s*:\\s*)8789", "$1" + door.getLocalPort()).getBytes(StandardCharsets.UTF_8);
                x.sendResponseHeaders(status, b.length);
                try (OutputStream o = x.getResponseBody()) { o.write(b); }
            });
            http.start();
            go(() -> {
                while (true) {
                    Socket tablet = door.accept(), pc = new Socket();
                    pc.setReceiveBufferSize(8192); // fills up soon when frozen
                    pc.setTcpNoDelay(true);
                    tablet.setTcpNoDelay(true);
                    try { pc.connect(new InetSocketAddress("127.0.0.1", 8789), 3000); } catch (IOException e) { tablet.close(); continue; }
                    socks.add(tablet);
                    socks.add(pc);
                    boolean[] f = frozen;
                    go(() -> pass(tablet, pc, f));
                    go(() -> pass(pc, tablet, f));
                }
            });
        }

        interface Job { void run() throws Exception; }

        static void go(Job j) {
            Thread t = new Thread(() -> { try { j.run(); } catch (Exception e) { /* a closed socket */ } });
            t.setDaemon(true);
            t.start();
        }

        static void pass(Socket from, Socket to, boolean[] f) throws Exception {
            byte[] b = new byte[16384];
            try {
                InputStream in = from.getInputStream();
                for (int n; (n = in.read(b)) >= 0; ) {
                    synchronized (f) { while (f[0]) f.wait(); } // for good: these two never hear of each other again
                    to.getOutputStream().write(b, 0, n);
                }
            } finally {
                synchronized (f) { while (f[0]) f.wait(); }
                from.close();
                to.close();
            }
        }

        void cut() throws IOException { synchronized (socks) { for (Socket s : socks) s.close(); socks.clear(); } }

        /** What is connected now goes silent without closing; later connections work. */
        void freeze() {
            boolean[] f = frozen;
            frozen = new boolean[]{false};
            synchronized (f) { f[0] = true; }
        }
    }

    // --------------------------------------------------------- waiting
    private static String next(String start, int seconds) throws Exception {
        long until = System.nanoTime() + seconds * 1_000_000_000L;
        while (true) {
            String s = events.poll(Math.max(0, until - System.nanoTime()), TimeUnit.NANOSECONDS);
            if (s == null) throw new AssertionError("FAILED: waited " + seconds + " s for \"" + start + "\"");
            if (s.startsWith(start)) return s;
            if (s.startsWith("end")) throw new AssertionError("FAILED: waited for \"" + start + "\", but the display ended: " + s.substring(4));
        }
    }

    private static List<String> seen() throws IOException {
        if (!Files.exists(log)) return new ArrayList<>();
        List<String> all = new ArrayList<>(List.of(new String(Files.readAllBytes(log), StandardCharsets.UTF_8).split("\r?\n")));
        return all.subList(Math.min(mark, all.size()), all.size());
    }

    private static void fresh() throws IOException { mark = 0; mark = seen().size(); }

    private static void windows(Predicate<List<String>> p, String what) throws Exception {
        long until = System.nanoTime() + 6_000_000_000L;
        while (!p.test(seen())) {
            if (System.nanoTime() > until) throw new AssertionError("FAILED: " + what + "\n  Windows got " + seen());
            Thread.sleep(50);
        }
        System.out.println("ok: " + what);
    }

    private static String only(List<String> l, String... starts) {
        StringBuilder b = new StringBuilder();
        for (String s : l) for (String w : starts) if (s.startsWith(w)) b.append(b.length() > 0 ? ", " : "").append(s);
        return b.toString();
    }

    private static DisplayLink open(String base, String pin) throws IOException {
        events.clear();
        boolean[] first = new boolean[1];
        DisplayLink l = new DisplayLink(base, pin, "GAMING-PC", 1920, 1200, 60, new DisplayLink.Listener() {
            @Override public void onStart(boolean relative) { first[0] = true; events.add("start " + relative); }
            @Override public void onConfig(int w, int h) { events.add("config " + w + "x" + h); }
            @Override public void onFrame(boolean key, byte[] b, int off, int end) {
                if (first[0]) events.add("frame key=" + key + " sps=" + (Wire.nal(b, off, end, 7) != null) + " pps=" + (Wire.nal(b, off, end, 8) != null));
                first[0] = false;
                frames.incrementAndGet();
            }
            @Override public void onLost() { events.add("lost"); }
            @Override public void onEnd(String why) { events.add("end " + why); }
            @Override public String stats() { return "{\"t\":\"stats\",\"decoded\":" + frames.get() + ",\"dropped\":0,\"backlog\":0,\"jitter_ms\":1.5}"; }
        });
        l.begin(); // with the tablet's real time limits
        return l;
    }

    private static final String FIRST = "frame key=true sps=true pps=true";

    private static boolean running(String pin) throws IOException {
        HttpURLConnection c = (HttpURLConnection) new URL(PC + "/display").openConnection();
        c.setRequestProperty("X-Deck-Pin", pin);
        try (InputStream in = c.getInputStream()) { return "true".equals(Wire.field(new String(in.readAllBytes(), StandardCharsets.UTF_8), "running")); }
    }

    /** For the log: what Windows still has open on the stream's port. */
    private static void connections(String when) throws Exception {
        Process n = new ProcessBuilder("netstat", "-ano", "-p", "TCP").redirectErrorStream(true).start();
        System.out.println("   " + when + ":");
        for (String s : new String(n.getInputStream().readAllBytes(), StandardCharsets.UTF_8).split("\r?\n")) if (s.contains(":8789 ")) System.out.println("   " + s.trim());
    }

    // ------------------------------------------------------------ checks
    private static void run(String pin) throws Exception {
        Relay relay = new Relay();
        DisplayLink l = open(relay.base, pin);
        ok(next("start", 20).equals("start true"), "connected, and the PC moves its own pointer");
        String size = next("config", 30);
        ok(size.matches("config [1-9]\\d+x[1-9]\\d+"), size);
        next(FIRST, 10);
        ok(true, "the first frame is a key frame the decoder can start with");

        // the trackpad, with the gestures' times made up
        Trackpad p = new Trackpad(l::send, 1);
        p.relative = true;
        p.w = 1000;
        p.h = 500;
        l.send("{\"t\":\"pointer\",\"x\":0.5,\"y\":0.5,\"buttons\":0}");
        Thread.sleep(500);
        fresh();
        p.down(1, 100, 100, 0);
        p.move(1, 200, 150);
        p.up(1, 900);
        windows(s -> only(s, "cursor").length() > 0, "one finger moves the pointer");
        fresh();
        p.down(1, 10, 10, 2000);
        p.up(1, 2080);
        p.down(1, 10, 10, 2200);
        p.up(1, 2280);
        windows(s -> only(s, "left").equals("left down, left up, left down, left up"), "a double tap is two clicks");
        Thread.sleep(500);
        ok(only(seen(), "left", "right").equals("left down, left up, left down, left up"), "and no more than two");
        fresh();
        p.down(1, 100, 300, 5000);
        p.down(2, 200, 300, 5005);
        p.move(1, 100, 200);
        p.move(2, 200, 200);
        p.up(1, 5600);
        p.up(2, 5610);
        windows(s -> only(s, "wheel -").length() > 0, "two fingers going up scroll down");
        fresh();
        p.down(1, 100, 300, 9000);
        p.down(2, 200, 300, 9005);
        p.up(1, 9080);
        p.up(2, 9085);
        windows(s -> only(s, "right").equals("right down, right up"), "a two-finger tap is a right click");

        // the on-screen keyboard: every key, as the scan code Windows uses
        DisplayKeys k = new DisplayKeys(l::send);
        fresh();
        List<String> want = new ArrayList<>();
        for (DisplayKeys.Key[] row : DisplayKeys.ROWS) for (DisplayKeys.Key key : row) {
            k.press(key.code);
            int scan = key.code == 103 ? 0x148 : key.code == 105 ? 0x14B : key.code == 106 ? 0x14D : key.code == 108 ? 0x150 : key.code == 111 ? 0x153 : key.code;
            want.add("key down " + scan);
            want.add("key up " + scan);
        }
        windows(s -> only(s, "key").equals(String.join(", ", want)), "all " + want.size() / 2 + " keys arrive, in order");
        fresh();
        k.tapMod(DisplayKeys.SHIFT);
        k.press(30);
        windows(s -> only(s, "key").equals("key down 42, key down 30, key up 30, key up 42"), "Shift goes round the next key");

        // the connection drops in the middle of a drag
        fresh();
        l.send("{\"t\":\"move\",\"dx\":0,\"dy\":0,\"buttons\":1}");
        windows(s -> only(s, "left").equals("left down"), "a button is held");
        relay.cut();
        next("lost", 5);
        next(FIRST, 25);
        windows(s -> only(s, "left").equals("left down, left up"), "after a cut the picture is back and the button is let go");

        // lost Wi-Fi: nothing arrives either way, and nobody is told. The PC gives
        // up, with its old connection still half open, before the network is back.
        relay.down = true;
        relay.freeze();
        long until = System.nanoTime() + 20_000_000_000L;
        while (running(pin)) {
            if (System.nanoTime() > until) throw new AssertionError("FAILED: the PC keeps the display of a tablet that is gone");
            Thread.sleep(50);
        }
        ok(true, "without Wi-Fi the PC ends the display");
        connections("port 8789 then");
        next("lost", 15);
        relay.down = false;
        next("start", 45);
        connections("port 8789 after starting again");
        next(FIRST, 30);
        ok(true, "when the network is back, so is the picture");

        // the tablet's own Stop
        fresh();
        l.send("{\"t\":\"key\",\"code\":42,\"down\":true}");
        windows(s -> only(s, "key").equals("key down 42"), "Shift is held");
        l.stop();
        windows(s -> only(s, "key").equals("key down 42, key up 42"), "Stop on the tablet lets go of it");
        Thread.sleep(1500);
        ok(events.stream().noneMatch(e -> e.startsWith("end")), "stopping isn't reported as an ending");

        open(relay.base, "wrong");
        ok(events.poll(10, TimeUnit.SECONDS).startsWith("end The PIN changed."), "a wrong PIN is explained");
        DisplayLink again = open(relay.base, pin);
        next(FIRST, 30);
        ok(true, "it starts again after Stop");
        again.stop();
        Thread.sleep(1500);
    }
}
