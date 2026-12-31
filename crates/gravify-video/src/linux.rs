//! Linux Canvas decoding via system GStreamer (`gst-launch-1.0` + `decodebin`, which uses VA-API
//! hardware decoding when available). Falls back silently to the still cover when GStreamer or its
//! H.264 plugins are not installed.

use crate::clip::TempClip;
use crate::mp4::{scaled_size, video_dimensions};
use crate::worker::Shared;
use crate::Frame;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const FPS: u32 = 24;
const FRAME_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / FPS as u64);

static HAS_GSTREAMER: OnceLock<bool> = OnceLock::new();

fn gstreamer_available() -> bool {
    *HAS_GSTREAMER.get_or_init(|| {
        Command::new("gst-launch-1.0")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn play(
    shared: &Shared,
    epoch: u64,
    bytes: &[u8],
    url: &Arc<str>,
    height: u32,
    wake: &dyn Fn(),
    rgba: bool,
) {
    if !gstreamer_available() {
        return;
    }
    let Some(src_dim) = video_dimensions(bytes) else { return };
    let Some((w, h)) = scaled_size(src_dim, height) else { return };
    let Some(clip) = TempClip::write(bytes) else { return };
    let format = if rgba { "RGBA" } else { "BGRA" };
    let frame_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if frame_bytes == 0 || frame_bytes > 16 * 1024 * 1024 {
        return;
    }

    let caps = format!("video/x-raw,format={format},width={w},height={h},framerate={FPS}/1");
    let location = clip.0.to_string_lossy().into_owned();

    // Loop the Canvas clip until cancelled or a decode pass yields zero frames.
    while shared.wait(epoch, Instant::now()) {
        let Ok(child) = Command::new("gst-launch-1.0")
            .args([
                "-q",
                "filesrc",
                &format!("location={location}"),
                "!",
                "decodebin",
                "!",
                "videoconvert",
                "!",
                "videoscale",
                "!",
                "videorate",
                "!",
                &caps,
                "!",
                "fdsink",
                "fd=1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        let mut child = ChildGuard(child);
        let Some(mut stdout) = child.0.stdout.take() else { return };
        let mut frames = 0u64;
        let mut origin = Instant::now();

        while shared.wait(epoch, Instant::now()) {
            let mut buf = vec![0u8; frame_bytes];
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            if frames == 0 {
                origin = Instant::now();
            }
            let timestamp = FRAME_PERIOD.saturating_mul(frames as u32);
            let due = origin + timestamp;
            if !shared.wait(epoch, due) {
                return;
            }
            let frame = Frame { url: url.clone(), width: w, height: h, stride: w * 4, pixels: buf, timestamp };
            if !shared.deliver(epoch, frame) {
                return;
            }
            wake();
            frames += 1;
        }
        if frames == 0 {
            // Decoder failed to produce any frames (missing plugin or corrupt clip); show still cover.
            return;
        }
    }
}
