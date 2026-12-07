package io.github.tadagambura.glassdeck;

import java.io.DataInputStream;
import java.io.IOException;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Extra Display's messages as bytes. No Android classes: android/test.sh runs it on the JVM. */
final class Wire {
    static final int CONFIG = 1, KEY = 2, DELTA = 3, BYE = 5;
    static final int MAX = 8 * 1024 * 1024;
    /** type byte + 8-byte time before a frame's H.264 */
    static final int FRAME_HEAD = 9;

    /** One message from the PC. The buffer is reused by the next read. */
    static final class In {
        byte[] buf = new byte[256 * 1024];
        int len;

        int type() { return buf[0]; }

        String text() { return new String(buf, 1, len - 1, java.nio.charset.StandardCharsets.UTF_8); }

        void read(DataInputStream in) throws IOException {
            int n = in.readInt();
            if (n < 1 || n > MAX) throw new IOException("a message of " + (n & 0xFFFFFFFFL) + " bytes");
            if (n > buf.length) buf = new byte[Math.min(MAX, Math.max(n, buf.length * 2))];
            in.readFully(buf, 0, n);
            len = n;
        }
    }

    /** The first NAL unit of this type (7 SPS, 8 PPS) with a start code, or null. */
    static byte[] nal(byte[] b, int off, int end, int type) {
        int at = start(b, off, end);
        while (at < end) {
            int next = start(b, at, end);
            if ((b[at] & 31) == type) {
                int stop = next < end ? next - 3 : end;
                while (stop > at && b[stop - 1] == 0) stop--; // a 4-byte start code's zero, or padding
                byte[] out = new byte[stop - at + 4];
                out[3] = 1;
                System.arraycopy(b, at, out, 4, stop - at);
                return out;
            }
            at = next;
        }
        return null;
    }

    /** Just after the next 00 00 01, or end. */
    private static int start(byte[] b, int from, int end) {
        for (int i = from; i + 3 < end; i++) if (b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1) return i + 3;
        return end;
    }

    /** A field of a flat JSON object, as text; null if it isn't there or is null. */
    static String field(String json, String name) {
        Matcher m = Pattern.compile("\"" + Pattern.quote(name) + "\"\\s*:\\s*(?:\"((?:[^\"\\\\]|\\\\.)*)\"|([-+.\\w]+))").matcher(json);
        if (!m.find()) return null;
        if (m.group(2) != null) return "null".equals(m.group(2)) ? null : m.group(2);
        return unescape(m.group(1));
    }

    static int number(String json, String name, int otherwise) {
        try { return (int) Double.parseDouble(field(json, name)); } catch (RuntimeException e) { return otherwise; }
    }

    /** PowerShell writes an apostrophe as ', so escapes do turn up in plain sentences. */
    private static String unescape(String s) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c != '\\' || i + 1 == s.length()) { out.append(c); continue; }
            c = s.charAt(++i);
            if (c == 'u' && i + 4 < s.length() && s.substring(i + 1, i + 5).matches("[0-9a-fA-F]{4}")) {
                out.append((char) Integer.parseInt(s.substring(i + 1, i + 5), 16));
                i += 4;
            } else out.append(c == 'n' ? '\n' : c == 't' ? '\t' : c == 'r' ? '\r' : c);
        }
        return out.toString();
    }

    /** A number for JSON, rounded to this many decimals. */
    static String num(double v, int decimals) {
        double k = Math.pow(10, decimals);
        double r = Math.round(v * k) / k;
        return r == (long) r ? Long.toString((long) r) : new java.math.BigDecimal(Double.toString(r)).toPlainString();
    }

    private Wire() { }
}
