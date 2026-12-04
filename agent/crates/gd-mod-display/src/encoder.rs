//! PipeWire → H.264: `gst-launch-1.0 pipewiresrc` writes raw frames into
//! `ffmpeg`, which encodes Annex-B H.264 (NVENC if present). Both processes
//! are killed when the [`Encoder`] is dropped.

use std::process::Stdio;

use tokio::process::{Child, ChildStdout, Command};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Nvenc,
    X264,
}

impl Kind {
    pub fn hardware(self) -> bool {
        self == Kind::Nvenc
    }
}

async fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let fut = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(5), fut).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The best encoder this machine has, or why there is none.
pub async fn detect() -> Result<Kind, String> {
    if output("gst-inspect-1.0", &["pipewiresrc"]).await.is_none() {
        return Err("Extra Display needs GStreamer's PipeWire plugin (gstreamer1.0-pipewire).".into());
    }
    let Some(list) = output("ffmpeg", &["-hide_banner", "-encoders"]).await else {
        return Err("Extra Display needs ffmpeg to encode video.".into());
    };
    let has = |name: &str| list.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
    if has("h264_nvenc") && nvidia_present() {
        Ok(Kind::Nvenc)
    } else if has("libx264") {
        Ok(Kind::X264)
    } else {
        // frames are cut at AUDs, which OpenH264 can't emit
        Err("Extra Display needs an H.264 encoder in ffmpeg (NVENC or x264).".into())
    }
}

fn nvidia_present() -> bool {
    std::path::Path::new("/dev/nvidiactl").exists()
}

/// H.264 level for a size at 60 fps.
pub fn level(width: u32, height: u32) -> &'static str {
    match width * height {
        a if a <= 1920 * 1080 => "4.2",
        a if a <= 2560 * 1600 => "5.1",
        _ => "5.2",
    }
}

pub struct Encoder {
    _gst: Child,
    _ffmpeg: Child,
    pub out: ChildStdout,
}

pub fn ffmpeg_args(kind: Kind, width: u32, height: u32, kbps: u32) -> Vec<String> {
    let mut a: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-use_wallclock_as_timestamps",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgr0",
        "-s",
        &format!("{width}x{height}"),
        "-i",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let lvl = level(width, height);
    let codec: &[&str] = match kind {
        Kind::Nvenc => &[
            "-c:v",
            "h264_nvenc",
            "-preset",
            "p1",
            "-tune",
            "ull",
            "-zerolatency",
            "1",
            "-delay",
            "0",
            "-bf",
            "0",
            "-rc",
            "vbr",
            "-profile:v",
            "high",
            "-aud",
            "1",
            "-forced-idr",
            "1",
        ],
        Kind::X264 => &[
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-bf",
            "0",
            "-profile:v",
            "high",
            "-x264-params",
            "aud=1",
        ],
    };
    a.extend(codec.iter().map(|s| s.to_string()));
    // the rate: average, a 1.5x peak, and a buffer of ~1/4 s so it reacts fast
    a.extend([
        "-b:v".to_string(),
        format!("{kbps}k"),
        "-maxrate".to_string(),
        format!("{}k", kbps * 3 / 2),
        "-bufsize".to_string(),
        format!("{}k", (kbps / 4).max(500)),
    ]);
    a.extend(
        [
            "-level:v",
            lvl,
            // a key frame at most every 2 s of wall time, each with SPS/PPS in-band
            "-force_key_frames",
            "expr:gte(t,n_forced*2)",
            "-bsf:v",
            "dump_extra",
            "-fps_mode",
            "passthrough",
            "-flush_packets",
            "1",
            "-f",
            "h264",
            "-",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    a
}

pub fn gst_args(node: u32, width: u32, height: u32, max_fps: u32) -> Vec<String> {
    let mut a = vec![
        "-q".to_string(),
        "pipewiresrc".into(),
        format!("path={node}"),
        "always-copy=true".into(),
        "do-timestamp=true".into(),
        "!".into(),
        // asking for the size makes Mutter give the virtual monitor that size;
        // don't pin a framerate (frames are damage-driven, see spike X1)
        format!("video/x-raw,width={width},height={height}"),
    ];
    if max_fps < 60 {
        a.extend(["!".into(), "videorate".into(), "drop-only=true".into(), format!("max-rate={max_fps}")]);
    }
    a.extend(
        ["!", "videoconvert", "!", "video/x-raw,format=BGRx", "!", "fdsink", "fd=1", "sync=false"].map(String::from),
    );
    a
}

impl Encoder {
    pub fn spawn(kind: Kind, node: u32, width: u32, height: u32, max_fps: u32, kbps: u32) -> std::io::Result<Self> {
        let mut gst = Command::new("gst-launch-1.0")
            .args(gst_args(node, width, height, max_fps))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let raw: Stdio = gst.stdout.take().ok_or_else(|| std::io::Error::other("no gst stdout"))?.try_into()?;
        let mut ffmpeg = Command::new("ffmpeg")
            .args(ffmpeg_args(kind, width, height, kbps))
            .stdin(raw)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let out = ffmpeg.stdout.take().ok_or_else(|| std::io::Error::other("no ffmpeg stdout"))?;
        Ok(Self { _gst: gst, _ffmpeg: ffmpeg, out })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_cover_the_size_at_60fps() {
        assert_eq!(level(1920, 1080), "4.2");
        assert_eq!(level(2560, 1600), "5.1");
        assert_eq!(level(3840, 2160), "5.2");
    }

    #[test]
    fn args_ask_for_in_band_headers_and_no_b_frames() {
        let a = ffmpeg_args(Kind::Nvenc, 1920, 1080, 8_000).join(" ");
        assert!(a.contains("-b:v 8000k -maxrate 12000k -bufsize 2000k"), "{a}");
        assert!(
            ffmpeg_args(Kind::X264, 1280, 720, 3_000).join(" ").contains("-b:v 3000k -maxrate 4500k -bufsize 750k")
        );
        assert!(
            a.contains("-bsf:v dump_extra")
                && a.contains("-bf 0")
                && a.contains("-aud 1")
                && a.contains("-s 1920x1080")
        );
        let g = gst_args(42, 1920, 1080, 30).join(" ");
        assert!(g.contains("path=42") && g.contains("width=1920,height=1080") && g.contains("max-rate=30"));
        assert!(!gst_args(42, 1920, 1080, 60).join(" ").contains("videorate"));
    }
}
