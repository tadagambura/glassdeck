package io.github.tadagambura.glassdeck;

import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/** Run by android/test.sh. A plain main(), so it needs nothing but a JDK. */
public final class DisplayTest {
    private static int checks;

    private static void eq(Object got, Object want, String what) {
        checks++;
        if (!want.equals(got)) throw new AssertionError(what + "\n  want " + want + "\n  got  " + got);
    }

    public static void main(String[] args) throws Exception {
        wire();
        trackpad();
        keys();
        link(args[0]);
        System.out.println(checks + " checks passed");
        System.exit(0);
    }

    // ------------------------------------------------------------- bytes
    private static void wire() throws Exception {
        eq(Wire.field("{\"a\":1,\"reason\":\"It\\u0027s \\\"off\\\"\\\\\"}", "reason"), "It's \"off\"\\", "escapes");
        eq(String.valueOf(Wire.field("{\"reason\":null}", "reason")), "null", "a null field");
        eq(Wire.number("{\"port\" : 8789}", "port", 0), 8789, "a number");
        eq(Wire.number("{}", "port", 7), 7, "a missing number");
        eq(Wire.num(0.0000123456, 6), "0.000012", "no exponents");
        eq(Wire.num(-2.0, 5), "-2", "whole numbers");

        byte[] f = {9, 9, 0, 0, 0, 1, 9, 1, 0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4};
        eq(Arrays.toString(Wire.nal(f, 2, f.length, 7)), "[0, 0, 0, 1, 103, 1, 2]", "SPS");
        eq(Arrays.toString(Wire.nal(f, 2, f.length, 8)), "[0, 0, 0, 1, 104, 3]", "PPS");
        eq(Wire.nal(f, 2, f.length, 1) == null, true, "no such unit");

        Wire.In in = new Wire.In();
        in.read(new DataInputStream(new ByteArrayInputStream(new byte[]{0, 0, 0, 3, 5, '{', '}'})));
        eq(in.type() + in.text(), "5{}", "a message");
        for (byte[] bad : new byte[][]{{0, 0, 0, 0}, {(byte) 255, 0, 0, 0}, {1, 0, 0, 0}}) {
            boolean refused = false;
            try { in.read(new DataInputStream(new ByteArrayInputStream(bad))); } catch (java.io.EOFException e) { /* tried to read it */ } catch (IOException e) { refused = true; }
            eq(refused, true, "a bad length is refused");
        }
    }

    // ---------------------------------------------------------- trackpad
    private static final List<String> sent = new ArrayList<>();

    private static Trackpad pad(boolean relative) {
        sent.clear();
        Trackpad p = new Trackpad(sent::add, 1);
        p.relative = relative;
        p.w = 1000;
        p.h = 500;
        return p;
    }

    private static String last() { return sent.get(sent.size() - 1); }

    private static String buttons() {
        StringBuilder b = new StringBuilder();
        for (String m : sent) if (m.contains("buttons")) b.append(Wire.field(m, "buttons"));
        return b.toString();
    }

    private static void trackpad() {
        Trackpad p = pad(false);
        p.down(1, 100, 100, 0);
        p.move(1, 200, 150);
        p.up(1, 500);
        eq(last(), "{\"t\":\"pointer\",\"x\":0.6,\"y\":0.6,\"buttons\":0}", "one finger moves the pointer from where it was");
        p.down(1, 900, 400, 1000);
        p.move(1, 890, 400);
        eq(Wire.field(last(), "x"), "0.59", "a new touch doesn't make it jump");
        p.move(1, -9000, 9000);
        eq(Wire.field(last(), "x") + Wire.field(last(), "y"), "01", "an absolute pointer stays on the screen");

        p = pad(true);
        p.down(1, 0, 0, 0);
        p.move(1, -5000, 250);
        eq(last(), "{\"t\":\"move\",\"dx\":-5,\"dy\":0.5,\"buttons\":0}", "a relative one runs on past the edge");

        p = pad(true);
        p.down(1, 10, 10, 0);
        p.up(1, 100);
        eq(buttons(), "10", "a tap clicks");
        p.down(1, 10, 10, 1000);
        p.up(1, 1600);
        p.down(1, 10, 10, 3000);
        p.move(1, 60, 10);
        p.up(1, 3100);
        eq(buttons(), "100", "a long or moving touch doesn't");

        p = pad(true);
        p.down(1, 10, 10, 0);
        p.up(1, 100);
        p.down(1, 10, 10, 250);
        p.move(1, 110, 10);
        p.up(1, 900);
        eq(buttons(), "10110", "tap, then hold, drags and lets go");
        sent.clear();
        p.down(1, 10, 10, 2000);
        p.up(1, 2050);
        p.down(1, 10, 10, 2150);
        p.up(1, 2200);
        eq(buttons(), "1010", "a double tap is exactly two clicks");

        p = pad(true);
        p.down(1, 100, 300, 0);
        p.down(2, 200, 300, 5);
        p.move(1, 100, 200);
        p.move(2, 200, 200);
        p.up(1, 600);
        p.move(2, 250, 200);
        p.up(2, 610);
        int dy = 0;
        for (String m : sent) dy += Wire.number(m, "dy", 0);
        eq(dy > 50 && dy <= 200, true, "two fingers scroll");
        eq(buttons(), "", "and don't click or move");
        p.down(1, 100, 300, 1000);
        p.down(2, 200, 300, 1005);
        p.up(1, 1100);
        p.up(2, 1110);
        eq(buttons(), "20", "a two-finger tap right-clicks");
        sent.clear();
        for (int i = 1; i <= 3; i++) p.down(i, 100 * i, 300, 2000);
        for (int i = 1; i <= 3; i++) p.up(i, 2050);
        eq(sent.size(), 0, "three fingers do nothing");

        p = pad(true);
        p.down(1, 10, 10, 0);
        p.up(1, 100);
        p.down(1, 10, 10, 200);
        p.reset();
        eq(buttons(), "1010", "reset lets go of a drag");
    }

    // -------------------------------------------------------------- keys
    private static String typed() {
        StringBuilder b = new StringBuilder();
        for (String m : sent) b.append("true".equals(Wire.field(m, "down")) ? "+" : "-").append(Wire.field(m, "code"));
        sent.clear();
        return b.toString();
    }

    private static void keys() {
        sent.clear();
        DisplayKeys k = new DisplayKeys(sent::add);
        k.press(30);
        eq(typed(), "+30-30", "a key");
        k.tapMod(DisplayKeys.CTRL);
        k.tapMod(DisplayKeys.SHIFT);
        k.press(44);
        eq(typed(), "+29+42+44-44-42-29", "modifiers go round the key");
        k.press(44);
        eq(typed(), "+44-44", "and apply once");
        k.tapMod(DisplayKeys.SHIFT);
        k.tapMod(DisplayKeys.SHIFT);
        k.press(30);
        k.press(30);
        eq(typed(), "+42+30-30-42+42+30-30-42", "two taps lock");
        k.tapMod(DisplayKeys.SHIFT);
        eq(k.isOn(DisplayKeys.SHIFT), false, "a third lets go");
        k.shortcut(0);
        eq(typed(), "+29+46-46-29", "Copy");
        eq(DisplayKeys.SHORTCUTS.length, DisplayKeys.SHORTCUT_NAMES.length, "every shortcut has a name");
        // spot checks against Linux's input-event-codes.h
        String all = "";
        for (DisplayKeys.Key[] row : DisplayKeys.ROWS) for (DisplayKeys.Key key : row) all += " " + key.label + "=" + key.code;
        for (String want : "1=2 0=11 -=12 ==13 Q=16 P=25 ]=27 A=30 L=38 '=40 Z=44 M=50 /=53".split(" ")) eq(all.contains(" " + want), true, "key code " + want);
    }

    // -------------------------------------------------------- connection
    private static final BlockingQueue<String> events = new LinkedBlockingQueue<>(), pc = new LinkedBlockingQueue<>();

    /** The next line that starts with this, skipping others. */
    private static String next(BlockingQueue<String> q, String start) throws Exception {
        long until = System.nanoTime() + 15_000_000_000L;
        String seen = "";
        while (true) {
            String s = q.poll(Math.max(0, until - System.nanoTime()), TimeUnit.NANOSECONDS);
            if (s == null) throw new AssertionError("waited for " + start + ", saw:" + seen);
            if (s.startsWith(start)) { checks++; return s; }
            if (!seen.endsWith(s)) seen += "\n  " + s;
        }
    }

    private static DisplayLink open(int port, String pin) throws IOException {
        events.clear();
        pc.clear();
        boolean[] first = new boolean[1];
        DisplayLink l = new DisplayLink("http://127.0.0.1:" + port, pin, "GAMING-PC", 1920, 1200, 60, new DisplayLink.Listener() {
            @Override public void onStart(boolean relative) { first[0] = true; events.add("start " + relative); }
            @Override public void onConfig(int w, int h) { events.add("config " + w + "x" + h); }
            @Override public void onFrame(boolean key, byte[] b, int off, int end) {
                if (first[0]) events.add("frame " + key + " " + (Wire.nal(b, off, end, 7) != null) + " " + (end - off));
                first[0] = false;
            }
            @Override public void onLost() { events.add("lost"); }
            @Override public void onEnd(String why) { events.add("end " + why); }
            @Override public String stats() { return "{\"t\":\"stats\",\"decoded\":1}"; }
        });
        l.retryMs = 100;
        l.silentMs = 1000;
        l.giveUpMs = 1500;
        l.begin();
        return l;
    }

    private static void link(String cli) throws Exception {
        Process node = new ProcessBuilder("node", cli).redirectError(ProcessBuilder.Redirect.INHERIT).start();
        try {
            PrintStream tell = new PrintStream(node.getOutputStream(), true);
            BufferedReader out = new BufferedReader(new InputStreamReader(node.getInputStream(), "UTF-8"));
            Thread t = new Thread(() -> { try { for (String s; (s = out.readLine()) != null; ) pc.add(s); } catch (IOException e) { /* it ended */ } });
            t.setDaemon(true);
            t.start();
            int port = Wire.number(next(pc, "{\"port\""), "port", 0);

            DisplayLink l = open(port, "123456");
            next(events, "start true");
            next(events, "config 1920x1200");
            next(events, "frame true true ");
            l.send("{\"t\":\"key\",\"code\":30,\"down\":true}");
            next(pc, "{\"input\":{\"t\":\"key\",\"code\":30");
            next(pc, "{\"input\":{\"t\":\"stats\"");

            tell.println("cut");
            next(events, "lost");
            next(events, "frame true true ");
            l.send("{\"t\":\"key\",\"code\":31,\"down\":true}");
            next(pc, "{\"input\":{\"t\":\"key\",\"code\":31");

            tell.println("mute"); // connected, but nothing comes
            next(events, "lost");
            tell.println("unmute");
            next(events, "frame true true ");

            tell.println("bye It's turned off on the PC.");
            eq(next(events, "end"), "end It's turned off on the PC.", "the PC's reason");

            l = open(port, "123456");
            next(events, "frame");
            l.stop();
            next(pc, "{\"post\":\"stop\"}");
            tell.println("status");
            eq(next(pc, "{\"did\":\"status\"").contains("\"running\":false"), true, "stop removes the monitor");
            eq(events.stream().anyMatch(e -> e.startsWith("end")), false, "stopping isn't reported as an ending");

            open(port, "000000");
            next(events, "end The PIN changed.");
            tell.println("refuse It needs the driver. That's all.");
            next(pc, "{\"did\"");
            open(port, "123456");
            eq(next(events, "end"), "end It needs the driver. That's all.", "a refusal");
            tell.println("accept");

            tell.println("mute"); // Windows takes its time to add the monitor
            next(pc, "{\"did\":\"mute\"");
            l = open(port, "123456");
            next(events, "config");
            eq(next(events, ""), "start true", "a slow first picture isn't a lost connection: it just asks again");
            tell.println("unmute");
            next(events, "frame true true ");
            l.stop();
            next(pc, "{\"post\":\"stop\"}");
            tell.println("mute");
            next(pc, "{\"did\":\"mute\"");
            open(port, "123456");
            next(events, "end GAMING-PC is connected, but sends no picture.");
            next(pc, "{\"post\":\"stop\"}");
            tell.println("unmute");
            next(pc, "{\"did\":\"unmute\"");

            tell.println("deaf");
            next(pc, "{\"did\":\"deaf\"");
            open(port, "123456");
            next(events, "end GAMING-PC answers, but no picture arrives.");
            next(pc, "{\"post\":\"stop\"}");
            tell.println("hear");
            next(pc, "{\"did\":\"hear\"");

            open(port, "123456");
            next(events, "frame");
            node.destroyForcibly().waitFor(); // the PC is gone for good
            next(events, "lost");
            next(events, "end Lost the connection to GAMING-PC.");
            open(port, "123456");
            next(events, "end Can't reach GAMING-PC.");
        } finally {
            node.destroyForcibly();
        }
    }
}
