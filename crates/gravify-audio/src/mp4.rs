//! The part of an MP4 file that says which frames belong to the song. Encoders add some before and behind it.

use std::io::{self, Read, Seek, SeekFrom};

/// In units of the time scale of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub skip: u64,
    pub length: Option<u64>,
    pub scale: u32,
}

#[derive(Clone, Copy)]
struct Part {
    kind: [u8; 4],
    from: u64,
    to: u64,
}

struct Walk<'a, R>(&'a mut R);

impl<R: Read + Seek> Walk<'_, R> {
    fn bytes(&mut self, at: u64, n: usize) -> io::Result<Vec<u8>> {
        let mut out = vec![0; n];
        self.0.seek(SeekFrom::Start(at))?;
        self.0.read_exact(&mut out)?;
        Ok(out)
    }

    fn parts(&mut self, from: u64, to: u64) -> io::Result<Vec<Part>> {
        let (mut at, mut out) = (from, Vec::new());
        while at + 8 <= to && out.len() < 4096 {
            let head = self.bytes(at, 8)?;
            let (mut size, mut body) = (u64::from(be32(&head, 0)), at + 8);
            if size == 1 {
                size = be64(&self.bytes(body, 8)?, 0);
                body += 8;
            } else if size == 0 {
                size = to - at;
            }
            let end = at.checked_add(size).filter(|e| *e >= body && *e <= to);
            let Some(end) = end else { break };
            out.push(Part { kind: [head[4], head[5], head[6], head[7]], from: body, to: end });
            at = end;
        }
        Ok(out)
    }

    fn part(&mut self, inside: Part, path: &[&[u8; 4]]) -> io::Result<Option<Part>> {
        let mut here = inside;
        for kind in path {
            match self.parts(here.from, here.to)?.into_iter().find(|p| &p.kind == *kind) {
                Some(p) => here = p,
                None => return Ok(None),
            }
        }
        Ok(Some(here))
    }

    /// The content, up to a sane size.
    fn content(&mut self, part: Part, max: u64) -> io::Result<Vec<u8>> {
        self.bytes(part.from, (part.to - part.from).min(max) as usize)
    }

    /// What iTunes writes: frames to skip and frames of the song.
    fn itunes(&mut self, moov: Part) -> io::Result<Option<(u64, u64)>> {
        let Some(mut meta) = self.part(moov, &[b"udta", b"meta"])? else { return Ok(None) };
        meta.from += 4;
        let Some(list) = self.part(meta, &[b"ilst"])? else { return Ok(None) };
        for tag in self.parts(list.from, list.to)?.into_iter().filter(|p| &p.kind == b"----") {
            let Some(name) = self.part(tag, &[b"name"])? else { continue };
            if !self.content(name, 64)?.ends_with(b"iTunSMPB") {
                continue;
            }
            let Some(data) = self.part(tag, &[b"data"])? else { continue };
            let data = self.content(data, 512)?;
            let text = String::from_utf8_lossy(data.get(8..).unwrap_or_default()).into_owned();
            let mut numbers = text.split_whitespace().skip(1).map(|n| u64::from_str_radix(n, 16));
            if let (Some(Ok(skip)), Some(Ok(_)), Some(Ok(length))) = (numbers.next(), numbers.next(), numbers.next()) {
                return Ok(Some((skip, length)));
            }
        }
        Ok(None)
    }
}

fn be32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be64(b: &[u8], at: usize) -> u64 {
    u64::from(be32(b, at)) << 32 | u64::from(be32(b, at + 4))
}

pub(crate) fn edit(reader: &mut (impl Read + Seek)) -> io::Result<Option<Edit>> {
    let len = reader.seek(SeekFrom::End(0))?;
    let mut walk = Walk(reader);
    let Some(moov) = walk.parts(0, len)?.into_iter().find(|p| &p.kind == b"moov") else { return Ok(None) };
    // Both headers have the time scale at the same place. Times before it are longer in version 1.
    let scale_of = |head: Vec<u8>| be32(&head, if head.first() == Some(&1) { 20 } else { 12 });
    let Some(mvhd) = walk.part(moov, &[b"mvhd"])? else { return Ok(None) };
    let movie_scale = scale_of(walk.content(mvhd, 64)?);
    for trak in walk.parts(moov.from, moov.to)?.into_iter().filter(|p| &p.kind == b"trak") {
        let Some(hdlr) = walk.part(trak, &[b"mdia", b"hdlr"])? else { continue };
        if walk.content(hdlr, 12)?.get(8..12) != Some(b"soun") {
            continue;
        }
        let Some(mdhd) = walk.part(trak, &[b"mdia", b"mdhd"])? else { continue };
        let scale = scale_of(walk.content(mdhd, 64)?);
        let itunes = walk.itunes(moov)?;
        if let Some((skip, length)) = itunes {
            return Ok(Some(Edit { skip, length: Some(length), scale }));
        }
        let Some(elst) = walk.part(trak, &[b"edts", b"elst"])? else { return Ok(None) };
        let list = walk.content(elst, 4096)?;
        let wide = list.first() == Some(&1);
        let row = if wide { 20 } else { 12 };
        for i in 0..(be32(&list, 4) as usize).min(list.len() / row) {
            let at = 8 + i * row;
            let (length, skip) = if wide {
                (be64(&list, at), be64(&list, at + 8) as i64)
            } else {
                (u64::from(be32(&list, at)), i64::from(be32(&list, at + 4) as i32))
            };
            // A negative start is a pause before the sound.
            if skip >= 0 {
                // Movies that count in milliseconds are too coarse to say where the sound ends.
                let length = (length > 0 && movie_scale >= scale)
                    .then(|| (u128::from(length) * u128::from(scale) / u128::from(movie_scale)) as u64);
                return Ok(Some(Edit { skip: skip as u64, length, scale }));
            }
        }
        return Ok(None);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn part(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
    }

    fn header(scale: u32) -> Vec<u8> {
        [&[0; 12][..], &scale.to_be_bytes(), &[0; 4]].concat()
    }

    fn movie(edits: &[u8], more: &[u8]) -> Vec<u8> {
        let hdlr = part(b"hdlr", &[&[0; 8][..], b"soun", &[0; 12]].concat());
        let mdia = part(b"mdia", &[part(b"mdhd", &header(44100)), hdlr].concat());
        let trak = part(b"trak", &[edits.to_vec(), mdia].concat());
        let moov = part(b"moov", &[part(b"mvhd", &header(1000)), trak, more.to_vec()].concat());
        [part(b"ftyp", b"M4A "), part(b"mdat", &[0; 99]), moov].concat()
    }

    #[test]
    fn the_list_of_edits_says_what_to_skip() {
        let row = |length: u32, start: i32| [&length.to_be_bytes()[..], &start.to_be_bytes(), &[0, 1, 0, 0]].concat();
        let list = [&[0, 0, 0, 0, 0, 0, 0, 2][..], &row(5, -1), &row(3000, 1024)].concat();
        let file = movie(&part(b"edts", &part(b"elst", &list)), &[]);
        let found = edit(&mut Cursor::new(file)).unwrap();
        assert_eq!(found, Some(Edit { skip: 1024, length: None, scale: 44100 }), "milliseconds are too coarse");
    }

    #[test]
    fn the_note_of_itunes_is_exact() {
        let text = b" 00000000 00000840 000001CA 00000000003F31F6 00000000";
        let tag = [
            part(b"mean", b"\0\0\0\0com.apple.iTunes"),
            part(b"name", b"\0\0\0\0iTunSMPB"),
            part(b"data", &[&[0; 8][..], text].concat()),
        ];
        let list = part(b"ilst", &part(b"----", &tag.concat()));
        let udta = part(b"udta", &part(b"meta", &[&[0; 4][..], &list].concat()));
        let found = edit(&mut Cursor::new(movie(&[], &udta))).unwrap();
        assert_eq!(found, Some(Edit { skip: 0x840, length: Some(0x3F31F6), scale: 44100 }));
    }

    #[test]
    fn nonsense_is_not_followed() {
        for file in [vec![], vec![0xff; 100], part(b"moov", &[0xff; 30]), part(b"moov", &part(b"trak", &[]))] {
            assert_eq!(edit(&mut Cursor::new(file)).unwrap(), None);
        }
    }
}
