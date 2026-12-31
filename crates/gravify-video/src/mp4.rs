//! Minimal ISO-BMFF / MP4 track-header (`tkhd`) dimension parser for sizing decoded Canvas frames
//! without needing an external media probe binary.

#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(crate) fn video_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    scan_container(bytes, 0)
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn scan_container(bytes: &[u8], depth: u8) -> Option<(u32, u32)> {
    if depth > 6 {
        return None;
    }
    let mut pos = 0usize;
    while pos + 8 <= bytes.len() {
        let size32 = u32::from_be_bytes(bytes[pos..pos + 4].try_into().ok()?) as u64;
        let kind = &bytes[pos + 4..pos + 8];
        let (header, size) = match size32 {
            0 => (8usize, (bytes.len() - pos) as u64),
            1 => {
                if pos + 16 > bytes.len() {
                    return None;
                }
                let size64 = u64::from_be_bytes(bytes[pos + 8..pos + 16].try_into().ok()?);
                (16usize, size64)
            }
            n => (8usize, n),
        };
        if size < header as u64 {
            return None;
        }
        let end = pos.checked_add(usize::try_from(size).ok()?)?;
        if end > bytes.len() {
            return None;
        }
        let payload = &bytes[pos + header..end];
        match kind {
            b"moov" | b"trak" => {
                if let Some(dim) = scan_container(payload, depth + 1) {
                    return Some(dim);
                }
            }
            b"tkhd" => {
                if let Some(dim) = parse_tkhd(payload) {
                    return Some(dim);
                }
            }
            _ => {}
        }
        pos = end;
    }
    None
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn parse_tkhd(payload: &[u8]) -> Option<(u32, u32)> {
    let version = *payload.first()?;
    // FullBox: version (1) + flags (3), then v0: 72 bytes before width/height; v1: 84 bytes before width/height.
    let offset = match version {
        0 => 4 + 72,
        1 => 4 + 84,
        _ => return None,
    };
    if payload.len() < offset + 8 {
        return None;
    }
    // Width and height are 16.16 unsigned fixed-point numbers.
    let w = u32::from_be_bytes(payload[offset..offset + 4].try_into().ok()?) >> 16;
    let h = u32::from_be_bytes(payload[offset + 4..offset + 8].try_into().ok()?) >> 16;
    (w >= 2 && h >= 2 && w <= 4096 && h <= 4096).then_some((w, h))
}

/// Scales `src` proportionally to `target_height` (clamped to `[2, 1080]`, never upscaling,
/// rounded to even dimensions).
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(crate) fn scaled_size((src_w, src_h): (u32, u32), target_height: u32) -> Option<(u32, u32)> {
    if src_w < 2 || src_h < 2 {
        return None;
    }
    let h = target_height.clamp(2, 1080).min(src_h) & !1;
    let h = h.max(2);
    let w = (((u64::from(src_w) * u64::from(h)) / u64::from(src_h)) as u32 & !1).max(2);
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_bytes(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_v0_and_v1_tkhd_dimensions_and_scales_preserving_aspect() {
        let mut tkhd_v0 = vec![0u8; 84];
        tkhd_v0[76..80].copy_from_slice(&(720u32 << 16).to_be_bytes());
        tkhd_v0[80..84].copy_from_slice(&(1280u32 << 16).to_be_bytes());
        let mp4 = box_bytes(b"moov", &box_bytes(b"trak", &box_bytes(b"tkhd", &tkhd_v0)));
        assert_eq!(video_dimensions(&mp4), Some((720, 1280)));
        assert_eq!(scaled_size((720, 1280), 640), Some((360, 640)));
        assert_eq!(scaled_size((720, 1280), 2000), Some((606, 1080)));

        let mut tkhd_v1 = vec![0u8; 96];
        tkhd_v1[0] = 1;
        tkhd_v1[88..92].copy_from_slice(&(540u32 << 16).to_be_bytes());
        tkhd_v1[92..96].copy_from_slice(&(960u32 << 16).to_be_bytes());
        let mp4_v1 = box_bytes(b"moov", &box_bytes(b"trak", &box_bytes(b"tkhd", &tkhd_v1)));
        assert_eq!(video_dimensions(&mp4_v1), Some((540, 960)));
        assert_eq!(video_dimensions(b"not an mp4"), None);
    }
}
