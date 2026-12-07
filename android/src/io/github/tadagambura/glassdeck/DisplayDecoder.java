package io.github.tadagambura.glassdeck;

import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaFormat;
import android.os.Build;
import android.util.Log;
import android.view.Surface;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Decodes Extra Display's H.264 straight onto a Surface, always showing the
 * newest frame. Frames come in on the link's thread, and leave on a thread of
 * the decoder's own.
 */
final class DisplayDecoder {
    interface Listener {
        /** Ask the PC for a key frame. */
        void needKey();

        /** The first picture after a start or restart is on the screen. */
        void onPicture();

        void onFailed(String why);
    }

    private static final String TAG = "GlassDeckDisplay";
    private static final String AVC = MediaFormat.MIMETYPE_VIDEO_AVC;
    private static final int WAIT_US = 50000;
    /** A decoder takes its first frames slowly. That isn't falling behind, so wait for it. */
    private static final int WARM_MS = 2000, WARM_WAIT_US = 500000;
    private static final int ASK_MS = 1000;

    private final Listener on;
    private final Object lock = new Object();
    // guarded by lock
    private Surface surface;
    private int width, height;
    private MediaCodec codec;
    private Output output;
    private boolean wantKey = true;
    private int failures;
    private long warmUntil, askedAt; // ms
    private final ArrayDeque<Long> arrivals = new ArrayDeque<>(); // ms, the last 2 s

    private final AtomicInteger decoded = new AtomicInteger(), dropped = new AtomicInteger(), inside = new AtomicInteger();

    DisplayDecoder(Listener on) { this.on = on; }

    /** null when the surface is about to go: on return nothing draws on it any more. */
    void setSurface(Surface s) {
        synchronized (lock) {
            release();
            surface = s;
        }
        if (s != null) on.needKey();
    }

    void configure(int w, int h) {
        synchronized (lock) {
            release();
            width = w;
            height = h;
            failures = 0;
        }
    }

    void close() { setSurface(null); }

    void frame(boolean key, byte[] buf, int off, int end) {
        String failed = null;
        boolean ask = false;
        synchronized (lock) {
            long now = System.nanoTime() / 1000000;
            arrivals.add(now);
            while (now - arrivals.peek() > 2000) arrivals.poll();
            if (surface == null || !surface.isValid() || width <= 0) { dropped.incrementAndGet(); return; }
            if (output != null && output.error != null) {
                failed = fail(output.error);
                ask = true;
            }
            if (failed == null && (!wantKey || key)) {
                try {
                    if (codec == null) start(buf, off, end);
                    int i = codec.dequeueInputBuffer(now < warmUntil ? WARM_WAIT_US : WAIT_US);
                    if (i < 0) { // falling behind: skip to a fresh key frame
                        dropped.incrementAndGet();
                        ask = true;
                        wantKey = true;
                    } else {
                        ByteBuffer in = codec.getInputBuffer(i);
                        in.clear();
                        if (in.capacity() < end - off) {
                            codec.queueInputBuffer(i, 0, 0, 0, 0);
                            throw new IllegalStateException("a frame of " + (end - off) + " bytes");
                        }
                        in.put(buf, off, end - off);
                        inside.incrementAndGet();
                        // our own clock as the frame's time, to measure the decoder's delay
                        codec.queueInputBuffer(i, 0, end - off, System.nanoTime() / 1000, key ? MediaCodec.BUFFER_FLAG_KEY_FRAME : 0);
                        wantKey = false;
                    }
                } catch (Exception e) {
                    failed = fail(e);
                    ask = true;
                }
            } else if (failed == null) {
                dropped.incrementAndGet();
                ask = now - askedAt > ASK_MS; // the PC may have skipped the last request
            }
            if (ask) askedAt = now;
        }
        if (failed != null && !failed.isEmpty()) on.onFailed(failed);
        else if (ask) on.needKey();
    }

    /** Under lock. -> "" to try again from a key frame, or why it's hopeless. */
    private String fail(Exception e) {
        Log.w(TAG, "decoder failed", e);
        if (output != null && output.shown) failures = 0; // it worked before this
        release();
        return ++failures < 3 ? "" : "This tablet couldn't show the picture (" + e.getClass().getSimpleName() + ").";
    }

    /** Under lock, with a key frame: it carries the SPS and PPS the decoder starts from. */
    private void start(byte[] buf, int off, int end) throws Exception {
        MediaFormat f = MediaFormat.createVideoFormat(AVC, width, height);
        byte[] sps = Wire.nal(buf, off, end, 7), pps = Wire.nal(buf, off, end, 8);
        if (sps == null || pps == null) throw new IllegalStateException("a key frame without SPS and PPS");
        f.setByteBuffer("csd-0", ByteBuffer.wrap(sps));
        f.setByteBuffer("csd-1", ByteBuffer.wrap(pps));
        f.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, Math.max(1 << 20, width * height));
        f.setInteger(MediaFormat.KEY_PRIORITY, 0); // real time
        MediaCodec c = MediaCodec.createDecoderByType(AVC);
        try {
            String name = c.getName();
            if (name.toLowerCase(java.util.Locale.ROOT).startsWith("omx.hisi")) {
                // Huawei's own switch on Android 10, before KEY_LOW_LATENCY existed
                f.setInteger("vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-req", 1);
                f.setInteger("vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-rdy", -1);
            } else if (Build.VERSION.SDK_INT >= 30
                    && c.getCodecInfo().getCapabilitiesForType(AVC).isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency)) {
                f.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
            }
            c.configure(f, surface, null, 0);
            c.start();
            Log.i(TAG, name + " " + width + "x" + height);
        } catch (Exception e) {
            c.release();
            throw e;
        }
        codec = c;
        warmUntil = System.nanoTime() / 1000000 + WARM_MS;
        inside.set(0);
        output = new Output(c);
        output.start();
    }

    /** Under lock. */
    private void release() {
        wantKey = true;
        if (codec == null) return;
        output.running = false;
        try { output.join(1000); } catch (InterruptedException e) { Thread.currentThread().interrupt(); }
        try { codec.stop(); } catch (IllegalStateException e) { /* it had failed */ }
        codec.release();
        codec = null;
        output = null;
        inside.set(0);
    }

    String stats() {
        double jitter = 0;
        synchronized (lock) {
            int n = arrivals.size() - 1;
            if (n >= 2) {
                double mean = (arrivals.getLast() - arrivals.getFirst()) / (double) n;
                long before = -1;
                for (long t : arrivals) {
                    if (before >= 0) jitter += Math.abs(t - before - mean);
                    before = t;
                }
                jitter /= n;
            }
        }
        return "{\"t\":\"stats\",\"decoded\":" + decoded.get() + ",\"dropped\":" + dropped.get() + ",\"rtt_ms\":null,\"backlog\":"
                + Math.max(0, inside.get()) + ",\"jitter_ms\":" + Wire.num(jitter, 1) + "}";
    }

    /** Takes finished frames out and puts the newest on the screen. */
    private final class Output extends Thread {
        private final MediaCodec c;
        volatile boolean running = true, shown;
        volatile Exception error;
        private long logAt = System.nanoTime() / 1000000 + 10000, delay, worst;
        private int count;

        Output(MediaCodec c) {
            super("display-output");
            this.c = c;
            setPriority(MAX_PRIORITY);
        }

        @Override
        public void run() {
            MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
            try {
                while (running) {
                    int newest = -1;
                    for (int i = c.dequeueOutputBuffer(info, 10000); i != MediaCodec.INFO_TRY_AGAIN_LATER; i = c.dequeueOutputBuffer(info, 0)) {
                        if (i < 0) continue; // a format change
                        if (newest >= 0) c.releaseOutputBuffer(newest, false);
                        newest = i;
                        inside.decrementAndGet();
                        decoded.incrementAndGet();
                        long took = System.nanoTime() / 1000 - info.presentationTimeUs;
                        delay += took;
                        worst = Math.max(worst, took);
                        count++;
                    }
                    if (newest >= 0) {
                        c.releaseOutputBuffer(newest, true);
                        if (!shown) { shown = true; on.onPicture(); }
                    }
                    log();
                }
            } catch (Exception e) {
                error = e; // the next frame starts over
            }
        }

        private void log() {
            long now = System.nanoTime() / 1000000;
            if (now < logAt) return;
            if (count > 0) Log.i(TAG, count + " frames in 10 s, in the decoder " + delay / count / 1000 + " ms on average, " + worst / 1000 + " ms at most; dropped " + dropped.get());
            logAt = now + 10000;
            delay = worst = count = 0;
        }
    }
}
