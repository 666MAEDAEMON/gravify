use crate::Frame;
use std::ptr::null_mut;
use std::sync::Arc;
use std::time::Duration;
use windows::core::{Interface, Result, GUID};
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8X8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToBoolean, PROPVARIANT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IStream, COINIT_MULTITHREADED, STREAM_SEEK_SET};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub(super) struct Foundation;

impl Foundation {
    pub fn start() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(err);
            }
        }
        Ok(Self)
    }
}

impl Drop for Foundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// A picture on the graphics card.
pub struct Surface {
    pub texture: ID3D11Texture2D,
    pub slice: u32,
    pub sample: Sample,
}

/// Keeps the decoder from using the texture again.
#[allow(dead_code)]
pub struct Sample(IMFSample);

// Media Foundation makes its objects for all threads.
unsafe impl Send for Sample {}

pub(super) fn own_device() -> Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    let device = device.ok_or(E_FAIL)?;
    // The decoder works on it from its own threads.
    let _ = unsafe { device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
    Ok(device)
}

unsafe fn graphics(device: &ID3D11Device) -> Result<IMFDXGIDeviceManager> {
    let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
    let mut token = 0;
    let mut manager = None;
    MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
    let manager = manager.ok_or(E_FAIL)?;
    manager.ResetDevice(device, token)?;
    Ok(manager)
}

// Configure the decoder before the first read. Some codecs expose no controls.
unsafe fn single_worker(source: &IMFSourceReader) -> Result<()> {
    let reader = source.cast::<IMFSourceReaderEx>()?;
    let mut transform = None;
    let mut category = GUID::zeroed();
    let mut index = 0;
    while !source.GetStreamSelection(index)?.as_bool() {
        index += 1;
    }
    reader.GetTransformForStream(index, 0, Some(&mut category), &mut transform)?;
    let codec = transform.ok_or(E_FAIL)?.cast::<ICodecAPI>()?;
    // The worker count is a signed INT32 in codecapi.h.
    codec.SetValue(&CODECAPI_AVDecNumWorkerThreads, &VARIANT::from(1i32))?;
    #[cfg(test)]
    eprintln!("decoder worker count={:?}", i32::try_from(&codec.GetValue(&CODECAPI_AVDecNumWorkerThreads)?));
    Ok(())
}

pub(super) fn pair(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

// SHCreateMemStream copies its input. Keep only that copy across loops and fallback.
pub(super) struct Clip(IStream);

impl Clip {
    pub fn new(bytes: Vec<u8>) -> Result<Self> {
        Ok(Self(unsafe { SHCreateMemStream(Some(&bytes)) }.ok_or(E_FAIL)?))
    }
}

pub(super) struct Reader {
    source: IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    interval: i64,
    start: Option<i64>,
    next: i64,
    /// The pictures stay on the device of the window.
    shared: bool,
}

impl Reader {
    pub fn open(clip: &Clip, height: u32, hardware: bool, device: Option<&ID3D11Device>) -> Result<Self> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 5)?;
            let attrs = attrs.ok_or(E_FAIL)?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            if hardware {
                // In software this flag loses the last frame of a loop.
                attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
                let manager = match device {
                    Some(device) => graphics(device)?,
                    None => graphics(&own_device()?)?,
                };
                attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            } else {
                attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)?;
            }
            // MF only sees a seekable local copy. It never receives the download URL.
            clip.0.Seek(0, STREAM_SEEK_SET, None)?;
            let input = MFCreateMFByteStreamOnStream(&clip.0)?;
            if let Ok(properties) = input.cast::<IMFAttributes>() {
                properties.SetString(&MF_BYTESTREAM_CONTENT_TYPE, windows::core::w!("video/mp4"))?;
            }
            let source = MFCreateSourceReaderFromByteStream(&input, &attrs)?;
            source.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            source.SetStreamSelection(VIDEO, true)?;
            let native = source.GetNativeMediaType(VIDEO, 0)?;
            if native.GetGUID(&MF_MT_MAJOR_TYPE)? != MFMediaType_Video
                || native.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_H264
            {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            match source.GetPresentationAttribute(VIDEO, &MF_SD_PROTECTED) {
                Ok(value) if PropVariantToBoolean(&value)?.as_bool() => return Err(MF_E_LICENSE_REQUIRED.into()),
                Err(err) if err.code() != MF_E_ATTRIBUTENOTFOUND => return Err(err),
                _ => {}
            }
            let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as u32, size as u32);
            if !(2..=4096).contains(&w) || !(2..=4096).contains(&h) || w * h > 8_388_608 {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            let height = height.clamp(2, h.min(1080)) & !1;
            let width = ((w * height + h / 2) / h).max(2) & !1;
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
            output.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            output.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            source.SetCurrentMediaType(VIDEO, None, &output)?;
            if !hardware {
                if let Err(_error) = single_worker(&source) {
                    #[cfg(test)]
                    eprintln!("decoder thread control unavailable: {:?}", _error.code());
                }
            }
            let stride = Self::check_format(&source, width, height)?;
            let rate = native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(pair(30, 1));
            let interval = (10_000_000 * i64::from(rate as u32) / (rate >> 32).max(1) as i64).clamp(83_333, 10_000_000);
            Ok(Self { source, width, height, stride, interval, start: None, next: 0, shared: device.is_some() })
        }
    }

    // The H.264 decoder can announce its output format again on the first sample.
    unsafe fn check_format(source: &IMFSourceReader, width: u32, height: u32) -> Result<i32> {
        let actual = source.GetCurrentMediaType(VIDEO)?;
        if actual.GetUINT64(&MF_MT_FRAME_SIZE)? != pair(width, height)
            || actual.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_RGB32
        {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        Ok(actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(-(width as i32) * 4))
    }

    pub fn rewind(&mut self) -> Result<()> {
        unsafe {
            self.source.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))?;
        }
        self.start = None;
        self.next = 0;
        Ok(())
    }

    pub fn read(&mut self, url: Arc<str>, rgba: bool) -> Result<Option<(Frame, Duration)>> {
        unsafe {
            for _ in 0..8 {
                let (mut flags, mut at, mut sample) = (0, 0, None);
                self.source.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(E_FAIL.into());
                }
                if flags
                    & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0) as u32
                    != 0
                {
                    self.stride = Self::check_format(&self.source, self.width, self.height)?;
                }
                if sample.is_none() && flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                let Some(sample) = sample else { continue };
                let duration = sample.GetSampleDuration().unwrap_or(self.interval);
                let duration = if duration > 0 { duration.clamp(83_333, 10_000_000) } else { self.interval };
                let mut pts = at.saturating_sub(*self.start.get_or_insert(at));
                if pts < self.next - self.interval / 2 || pts <= 0 || pts > self.next + 10_000_000 {
                    pts = self.next;
                }
                self.next = pts + duration;
                let surface = if self.shared { self.surface(&sample) } else { None };
                let pixels = match surface {
                    Some(_) => Vec::new(),
                    None => self.copy(&sample.ConvertToContiguousBuffer()?, rgba)?,
                };
                let frame = Frame {
                    url,
                    width: self.width,
                    height: self.height,
                    stride: self.width * 4,
                    pixels,
                    timestamp: ticks(pts),
                    surface,
                };
                return Ok(Some((frame, ticks(duration))));
            }
        }
        Err(E_FAIL.into())
    }

    /// The texture of a sample, if a window can show it as it is.
    unsafe fn surface(&self, sample: &IMFSample) -> Option<Surface> {
        if sample.GetBufferCount().ok()? != 1 {
            return None;
        }
        let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0).ok()?.cast().ok()?;
        let mut texture: Option<ID3D11Texture2D> = None;
        buffer.GetResource(&ID3D11Texture2D::IID, (&raw mut texture).cast()).ok()?;
        let texture = texture?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        let fits = desc.Format == DXGI_FORMAT_B8G8R8X8_UNORM && desc.Width >= self.width && desc.Height >= self.height;
        let slice = buffer.GetSubresourceIndex().ok()?;
        fits.then(|| Surface { texture, slice, sample: Sample(sample.clone()) })
    }

    unsafe fn copy(&self, buffer: &IMFMediaBuffer, rgba: bool) -> Result<Vec<u8>> {
        let (mut base, mut row, mut len, mut pitch) = (null_mut(), null_mut(), 0, self.stride);
        let mut out = vec![0u8; (self.width * self.height * 4) as usize];
        // A DXGI surface may have padding or a negative pitch. Lock2DSize supplies both limits.
        let surface = buffer.cast::<IMF2DBuffer2>().ok();
        if let Some(s) = &surface {
            s.Lock2DSize(MF2DBuffer_LockFlags_Read, &mut row, &mut pitch, &mut base, &mut len)?;
        } else {
            buffer.Lock(&mut base, None, Some(&mut len))?;
            row = if pitch < 0 {
                base.wrapping_add(pitch.unsigned_abs() as usize * (self.height - 1) as usize)
            } else {
                base
            };
        }
        let first = row as i64 - base as i64;
        let last = first + i64::from(pitch) * i64::from(self.height - 1);
        let stride = self.width as usize * 4;
        let valid = !base.is_null() && first.min(last) >= 0 && first.max(last) + stride as i64 <= i64::from(len);
        if valid {
            for (y, dst) in out.chunks_exact_mut(stride).enumerate() {
                let offset = (first + y as i64 * i64::from(pitch)) as usize;
                std::ptr::copy_nonoverlapping(base.add(offset), dst.as_mut_ptr(), stride);
            }
        }
        if let Some(s) = surface {
            s.Unlock2D()?;
        } else {
            buffer.Unlock()?;
        }
        if !valid {
            return Err(E_FAIL.into());
        }
        for px in out.as_chunks_mut::<4>().0 {
            if rgba {
                px.swap(0, 2);
            }
            px[3] = 255;
        }
        Ok(out)
    }
}

fn ticks(t: i64) -> Duration {
    Duration::from_nanos(t as u64 * 100)
}
