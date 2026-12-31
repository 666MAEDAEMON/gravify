//! macOS Canvas decoding via AVFoundation (`AVAssetReader` + VideoToolbox hardware decoding).
//! Falls back silently to the still cover on any decoding error.

use crate::clip::TempClip;
use crate::mp4::{scaled_size, video_dimensions};
use crate::worker::Shared;
use crate::Frame;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, Encoding, RefEncode};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

const K_CV_PIXEL_FORMAT_TYPE_32_BGRA: u32 = 0x4247_5241; // 'BGRA'
const K_CV_PIXEL_BUFFER_LOCK_READ_ONLY: u64 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

impl CMTime {
    fn to_duration(self) -> Option<Duration> {
        // kCMTimeFlags_Valid == 1
        if (self.flags & 1) == 0 || self.timescale <= 0 || self.value < 0 {
            return None;
        }
        let secs = self.value as f64 / f64::from(self.timescale);
        Duration::try_from_secs_f64(secs).ok()
    }
}

/// `CMSampleBufferRef` points to one. Debug builds compare the types of a message with the declared ones.
#[repr(C)]
struct CMSampleBuffer([u8; 0]);

// SAFETY: this is how the headers declare the type.
unsafe impl RefEncode for CMSampleBuffer {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("opaqueCMSampleBuffer", &[]));
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetImageBuffer(sbuf: *const CMSampleBuffer) -> *const c_void;
    fn CMSampleBufferGetPresentationTimeStamp(sbuf: *const CMSampleBuffer) -> CMTime;
    fn CMSampleBufferGetDuration(sbuf: *const CMSampleBuffer) -> CMTime;
}

#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    fn CVPixelBufferLockBaseAddress(pixel_buffer: *const c_void, lock_flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixel_buffer: *const c_void, unlock_flags: u64) -> i32;
    fn CVPixelBufferGetWidth(pixel_buffer: *const c_void) -> usize;
    fn CVPixelBufferGetHeight(pixel_buffer: *const c_void) -> usize;
    fn CVPixelBufferGetBytesPerRow(pixel_buffer: *const c_void) -> usize;
    fn CVPixelBufferGetBaseAddress(pixel_buffer: *const c_void) -> *const u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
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
    let Some(src_dim) = video_dimensions(bytes) else { return };
    let Some((target_w, target_h)) = scaled_size(src_dim, height) else { return };
    let Some(clip) = TempClip::write(bytes) else { return };

    while shared.wait(epoch, Instant::now()) {
        let frames =
            objc2::rc::autoreleasepool(|_| decode_once(shared, epoch, &clip.0, url, target_w, target_h, wake, rgba));
        if frames == 0 {
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_once(
    shared: &Shared,
    epoch: u64,
    path: &std::path::Path,
    url: &Arc<str>,
    target_w: u32,
    target_h: u32,
    wake: &dyn Fn(),
    rgba: bool,
) -> u64 {
    let path_str = NSString::from_str(&path.to_string_lossy());
    let file_url = NSURL::fileURLWithPath(&path_str);

    let Some(asset_cls) = AnyClass::get(c"AVURLAsset") else { return 0 };
    let Some(reader_cls) = AnyClass::get(c"AVAssetReader") else { return 0 };
    let Some(output_cls) = AnyClass::get(c"AVAssetReaderTrackOutput") else { return 0 };

    unsafe {
        let asset: Option<Retained<AnyObject>> =
            msg_send![asset_cls, URLAssetWithURL: &*file_url, options: std::ptr::null::<AnyObject>()];
        let Some(asset) = asset else { return 0 };

        let media_type = NSString::from_str("vide");
        let tracks: Option<Retained<NSArray<AnyObject>>> = msg_send![&*asset, tracksWithMediaType: &*media_type];
        let Some(tracks) = tracks else { return 0 };
        if tracks.is_empty() {
            return 0;
        }
        let track = tracks.objectAtIndex(0);

        let mut error: *mut NSError = std::ptr::null_mut();
        let reader: Option<Retained<AnyObject>> =
            msg_send![reader_cls, assetReaderWithAsset: &*asset, error: &mut error];
        let Some(reader) = reader else { return 0 };

        let k_fmt = NSString::from_str("PixelFormatType");
        let k_w = NSString::from_str("Width");
        let k_h = NSString::from_str("Height");
        let v_fmt = NSNumber::new_u32(K_CV_PIXEL_FORMAT_TYPE_32_BGRA);
        let v_w = NSNumber::new_u32(target_w);
        let v_h = NSNumber::new_u32(target_h);

        let keys: [&NSString; 3] = [&k_fmt, &k_w, &k_h];
        let vals: [&NSNumber; 3] = [&v_fmt, &v_w, &v_h];
        let settings = NSDictionary::<NSString, NSNumber>::from_slices(&keys, &vals);

        let output: Option<Retained<AnyObject>> = msg_send![
            output_cls,
            assetReaderTrackOutputWithTrack: &*track,
            outputSettings: &*settings
        ];
        let Some(output) = output else { return 0 };
        let _: () = msg_send![&*output, setAlwaysCopiesSampleData: false];

        let can_add: bool = msg_send![&*reader, canAddOutput: &*output];
        if !can_add {
            return 0;
        }
        let _: () = msg_send![&*reader, addOutput: &*output];
        let started: bool = msg_send![&*reader, startReading];
        if !started {
            return 0;
        }

        let mut origin = Instant::now();
        let mut frames = 0u64;

        while shared.wait(epoch, Instant::now()) {
            let sample: *const CMSampleBuffer = msg_send![&*output, copyNextSampleBuffer];
            if sample.is_null() {
                break;
            }
            let pts = CMSampleBufferGetPresentationTimeStamp(sample).to_duration().unwrap_or_default();
            let duration = CMSampleBufferGetDuration(sample).to_duration().unwrap_or(Duration::from_millis(42));
            let img = CMSampleBufferGetImageBuffer(sample);
            let frame = if !img.is_null() && CVPixelBufferLockBaseAddress(img, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY) == 0 {
                let w = CVPixelBufferGetWidth(img) as u32;
                let h = CVPixelBufferGetHeight(img) as u32;
                let src_stride = CVPixelBufferGetBytesPerRow(img);
                let base = CVPixelBufferGetBaseAddress(img);
                let dst_stride = (w as usize).saturating_mul(4);
                let mut pixels = vec![0u8; dst_stride.saturating_mul(h as usize)];
                if !base.is_null() && src_stride >= dst_stride {
                    for row in 0..h as usize {
                        let src = std::slice::from_raw_parts(base.add(row * src_stride), dst_stride);
                        let dst = &mut pixels[row * dst_stride..(row + 1) * dst_stride];
                        if rgba {
                            for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                                d[0] = s[2];
                                d[1] = s[1];
                                d[2] = s[0];
                                d[3] = 255;
                            }
                        } else {
                            dst.copy_from_slice(src);
                        }
                    }
                }
                CVPixelBufferUnlockBaseAddress(img, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY);
                Some(Frame { url: url.clone(), width: w, height: h, stride: w * 4, pixels, timestamp: pts })
            } else {
                None
            };
            CFRelease(sample.cast());

            let Some(frame) = frame else { continue };
            if frames == 0 {
                origin = Instant::now();
            }
            let due = origin + frame.timestamp;
            if !shared.wait(epoch, due) {
                let _: () = msg_send![&*reader, cancelReading];
                return frames;
            }
            let now = Instant::now();
            if now.saturating_duration_since(due) > duration {
                origin = now - frame.timestamp;
            }
            if !shared.deliver(epoch, frame) {
                let _: () = msg_send![&*reader, cancelReading];
                return frames;
            }
            wake();
            frames += 1;
        }
        let _: () = msg_send![&*reader, cancelReading];
        frames
    }
}
