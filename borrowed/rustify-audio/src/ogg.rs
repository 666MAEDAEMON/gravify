//! Ogg page boundary helpers for Spotify Vorbis streams.

/// Spotify Ogg files can start with a small non-Vorbis `OggS` page (e.g.
/// playlist/stream metadata). Skip leading pages until the Vorbis
/// identification header page (`\x01vorbis`).
pub fn vorbis_start(data: &[u8]) -> Result<usize, String> {
    let mut offset = 0usize;
    while offset + 27 <= data.len() {
        if &data[offset..offset + 4] != b"OggS" {
            return Err(format!("invalid Ogg page at {offset}"));
        }
        let segments = data[offset + 26] as usize;
        let header_size = 27 + segments;
        if offset + header_size > data.len() {
            return Err("truncated Ogg page".into());
        }
        let payload = offset + header_size;
        if payload + 7 <= data.len()
            && data[payload] == 1
            && &data[payload + 1..payload + 7] == b"vorbis"
        {
            return Ok(offset);
        }
        let page_size: usize = header_size
            + data[offset + 27..offset + header_size]
                .iter()
                .map(|&b| b as usize)
                .sum::<usize>();
        if offset + page_size > data.len() {
            return Err("invalid Ogg page size".into());
        }
        offset += page_size;
    }
    Err("no Vorbis header found in Ogg file".into())
}

/// Returns the byte range of the Vorbis logical stream inside a Spotify Ogg
/// container: skips the leading metadata page and trims trailing padding or
/// partial bytes after the last complete Ogg page.
pub fn ogg_stream_bounds(data: &[u8]) -> Result<(usize, usize), String> {
    let start = vorbis_start(data)?;
    let mut off = start;
    let mut end = start;
    while off + 27 <= data.len() {
        if &data[off..off + 4] != b"OggS" {
            break;
        }
        let segments = data[off + 26] as usize;
        let header_size = 27 + segments;
        if off + header_size > data.len() {
            break;
        }
        let body: usize = data[off + 27..off + header_size]
            .iter()
            .map(|&b| b as usize)
            .sum();
        let page_end = off + header_size + body;
        if page_end > data.len() {
            break;
        }
        off = page_end;
        end = page_end;
    }
    if end <= start {
        return Err("no complete Ogg pages after Vorbis header".into());
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"OggS");
        out.push(0);
        out.push(flags);
        out.extend_from_slice(&0i64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut remaining = payload.len();
        let mut lacing = Vec::new();
        while remaining >= 255 {
            lacing.push(255u8);
            remaining -= 255;
        }
        lacing.push(remaining as u8);
        out.push(lacing.len() as u8);
        out.extend_from_slice(&lacing);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn bounds_skip_metadata_page_and_trim_trailing_padding() {
        let mut data = page(6, b"spotify-metadata");
        let hdr = page(2, b"\x01vorbis\0\0\0\0\x02\x44\xac");
        let start = data.len();
        data.extend_from_slice(&hdr);
        let audio = page(0, b"audio-page-data");
        data.extend_from_slice(&audio);
        let end = data.len();
        data.extend_from_slice(&[0u8]);
        assert_eq!(ogg_stream_bounds(&data).unwrap(), (start, end));
    }

    #[test]
    fn bounds_include_full_last_page() {
        let hdr = page(2, b"\x01vorbis\0\0\0\0\x02\x44\xac");
        let mut data = hdr.clone();
        data.extend_from_slice(&page(0, &[1u8; 300]));
        let end = data.len();
        assert_eq!(ogg_stream_bounds(&data).unwrap(), (0, end));
    }
}
