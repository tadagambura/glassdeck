package io.github.tadagambura.glassdeck;

import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

/**
 * The on-screen keyboard's keys and logic. Codes are evdev numbers, which the
 * PC turns into its own. Ctrl, Alt, Win and Shift are sticky: one tap for the
 * next key, a second tap locks, a third lets go. The same behaviour as DeckKeys
 * in ui/deck-display.js. No Android classes: android/test.sh runs it on the JVM.
 */
final class DisplayKeys {
    static final int CTRL = 29, SHIFT = 42, ALT = 56, WIN = 125, SPACE = 57, BACKSPACE = 14, ENTER = 28;

    /** What a key cap shows, its code, and how wide it is (1 = a letter). */
    static final class Key {
        final String label;
        final int code;
        final float width;

        Key(String label, int code, float width) {
            this.label = label;
            this.code = code;
            this.width = width;
        }
    }

    static final Key[] MODS = {new Key("Ctrl", CTRL, 1), new Key("Alt", ALT, 1), new Key("Win", WIN, 1), new Key("Shift", SHIFT, 1)};

    static final String[] SHORTCUT_NAMES = {"Copy", "Paste", "Cut", "Undo", "Select all", "Switch app", "Close window", "Start"};
    static final int[][] SHORTCUTS = {{CTRL, 46}, {CTRL, 47}, {CTRL, 45}, {CTRL, 44}, {CTRL, 30}, {ALT, 15}, {ALT, 62}, {WIN}};

    static final Key[][] ROWS = {
        row(new Key("Esc", 1, 1.2f), "1234567890-=", 2, new Key("⌫", BACKSPACE, 1.6f)),
        row(new Key("Tab", 15, 1.4f), "QWERTYUIOP[]", 16, new Key("\\", 43, 1.4f)),
        row(null, "ASDFGHJKL;'", 30, new Key("Enter", ENTER, 2f)),
        row(null, "ZXCVBNM,./", 44, new Key("↑", 103, 1.2f), new Key("Del", 111, 1.4f)),
        {new Key("Space", SPACE, 6f), new Key("←", 105, 1.2f), new Key("↓", 108, 1.2f), new Key("→", 106, 1.2f)},
    };

    /** The letters of a row have consecutive codes. */
    private static Key[] row(Key first, String letters, int from, Key... last) {
        List<Key> r = new ArrayList<>();
        if (first != null) r.add(first);
        for (int i = 0; i < letters.length(); i++) r.add(new Key(letters.substring(i, i + 1), from + i, 1));
        Collections.addAll(r, last);
        return r.toArray(new Key[0]);
    }

    /** Keys that repeat while held, as on a real keyboard. */
    static boolean repeats(int code) {
        return code == BACKSPACE || code == 111 || code == SPACE || code == 103 || code == 105 || code == 106 || code == 108;
    }

    private final Consumer<String> send;
    private final Map<Integer, Boolean> mods = new LinkedHashMap<>(); // code -> locked

    DisplayKeys(Consumer<String> send) { this.send = send; }

    private void key(int code, boolean down) {
        send.accept("{\"t\":\"key\",\"code\":" + code + ",\"down\":" + down + "}");
    }

    void tapMod(int code) {
        Boolean locked = mods.get(code);
        if (locked == null) mods.put(code, false);
        else if (!locked) mods.put(code, true);
        else mods.remove(code);
    }

    boolean isOn(int mod) { return mods.containsKey(mod); }

    boolean isLocked(int mod) { return Boolean.TRUE.equals(mods.get(mod)); }

    void press(int code) {
        List<Integer> chord = new ArrayList<>(mods.keySet());
        chord.add(code);
        chord(chord);
        mods.values().removeIf(locked -> !locked);
    }

    void shortcut(int i) {
        List<Integer> chord = new ArrayList<>();
        for (int c : SHORTCUTS[i]) chord.add(c);
        chord(chord);
    }

    private void chord(List<Integer> codes) {
        for (int c : codes) key(c, true);
        for (int i = codes.size() - 1; i >= 0; i--) key(codes.get(i), false);
    }

    void clear() { mods.clear(); }
}
