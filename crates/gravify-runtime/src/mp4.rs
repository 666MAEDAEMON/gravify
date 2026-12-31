//! Accept only self-contained MP4 files. Media Foundation checks stream protection again.

fn atom<'a>(data: &mut &'a [u8]) -> Option<([u8; 4], &'a [u8])> {
    let kind = data.get(4..8)?.try_into().ok()?;
    let (header, size) = match u32::from_be_bytes(data[..4].try_into().ok()?) {
        0 => (8, data.len()),
        1 => (16, usize::try_from(u64::from_be_bytes(data.get(8..16)?.try_into().ok()?)).ok()?),
        n => (8, n as usize),
    };
    let payload = data.get(header..size)?;
    *data = &data[size..];
    Some((kind, payload))
}

fn local_references(mut data: &[u8], depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    while !data.is_empty() {
        let Some((kind, payload)) = atom(&mut data) else { return false };
        match &kind {
            b"trak" | b"mdia" | b"minf" | b"dinf" => {
                if !local_references(payload, depth + 1) {
                    return false;
                }
            }
            b"dref" => {
                let Some(mut entries) = payload.get(8..) else { return false };
                while !entries.is_empty() {
                    let Some((name, flags)) = atom(&mut entries) else { return false };
                    if &name != b"url " || flags != [0, 0, 0, 1] {
                        return false;
                    }
                }
            }
            _ => {}
        }
    }
    true
}

pub(crate) fn clear_clip(mut data: &[u8]) -> bool {
    let Some((kind, ftyp)) = atom(&mut data) else { return false };
    if &kind != b"ftyp" || ftyp.len() < 8 {
        return false;
    }
    let mut movie = false;
    let mut media = false;
    while !data.is_empty() {
        let Some((kind, payload)) = atom(&mut data) else { return false };
        match &kind {
            b"mdat" => media |= !payload.is_empty(),
            b"moov" => {
                if movie || payload.is_empty() || !local_references(payload, 0) {
                    return false;
                }
                // Reject protected sample descriptions before opening a decoder.
                if payload.windows(4).any(|tag| {
                    matches!(
                        tag,
                        b"encv" | b"enca" | b"sinf" | b"pssh" | b"tenc" | b"senc" | b"drms" | b"drmi" | b"cmov"
                    )
                }) {
                    return false;
                }
                movie = true;
            }
            b"free" | b"skip" | b"wide" | b"uuid" => {}
            _ => return false,
        }
    }
    movie && media
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        [((payload.len() + 8) as u32).to_be_bytes().as_slice(), kind, payload].concat()
    }

    #[test]
    fn rejects_truncation_protection_and_external_references() {
        let clip = |description: &[u8]| {
            [chunk(b"ftyp", b"isom0000"), chunk(b"moov", description), chunk(b"mdat", b"data")].concat()
        };
        let mut bytes = clip(&chunk(b"trak", &chunk(b"mdia", b"")));
        assert!(clear_clip(&bytes));
        bytes.pop();
        assert!(!clear_clip(&bytes));
        assert!(!clear_clip(&clip(&chunk(b"stsd", b"encv"))));
        let external = [vec![0; 8], chunk(b"url ", b"external")].concat();
        assert!(!clear_clip(&clip(&chunk(b"dref", &external))));
        assert!(!clear_clip(&[0; 64]));
    }
}
