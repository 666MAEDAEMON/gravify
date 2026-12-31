//! MP3: our own reading of the frames, because the place in the song is the number of the frame and has to be right
//! after a jump. The frames are decoded by Symphonia.

use crate::decode::{stereo, Fault, DAMAGED};
use crate::stream::{Reader, Watch};
use crate::window::Window;
use symphonia::core::codecs::{CodecParameters, Decoder as _, DecoderOptions, CODEC_TYPE_MP3};
use symphonia::core::formats::Packet;
use symphonia::default::codecs::MpaDecoder;

/// Frames before the target of a jump that are decoded for nothing. A frame refers to bits of the ones before it.
const RUN_UP: u64 = 12;
/// The place of every so many frames is remembered.
const MARK: u64 = 32;
/// A decoder starts to sound this late.
const DECODER_DELAY: u64 = 529;
/// How far the first frame may be from the beginning.
const SEARCH: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Head {
    /// What stays the same in all frames of a file: version, layer and sampling rate.
    kind: u32,
    rate: u32,
    kbps: u32,
    /// Samples in a frame, for each channel.
    samples: u64,
    size: usize,
    /// Where the note of the encoder is, if there is one.
    note: usize,
}

fn head(b: &[u8]) -> Option<Head> {
    let h = u32::from_be_bytes(b.get(..4)?.try_into().ok()?);
    let (version, layer) = (h >> 19 & 3, h >> 17 & 3);
    if h >> 21 != 0x7ff || version == 1 || layer != 1 {
        return None;
    }
    let old = version == 3;
    let kbps = if old {
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0]
    } else {
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0]
    }[(h >> 12 & 15) as usize];
    let rate = [44100, 48000, 32000, 0][(h >> 10 & 3) as usize] >> [2, 0, 1, 0][version as usize];
    if kbps == 0 || rate == 0 {
        return None;
    }
    let samples = if old { 1152 } else { 576 };
    let size = samples as usize / 8 * kbps as usize * 1000 / rate as usize + (h >> 9 & 1) as usize;
    let mono = h >> 6 & 3 == 3;
    let note = 4 + match (old, mono) {
        (true, false) => 32,
        (false, true) => 9,
        _ => 17,
    };
    Some(Head { kind: h & 0xfffe_0c00, rate, kbps, samples, size, note })
}

/// What the encoder says about the whole file.
#[derive(Default)]
struct Note {
    even: bool,
    frames: Option<u64>,
    /// For each hundredth of the song, where it is in the file in 256ths.
    table: Option<Vec<u8>>,
    /// Added before and behind the song.
    delay: u64,
    padding: u64,
}

fn note(frame: &[u8], h: Head) -> Option<Note> {
    let be32 = |at: usize| frame.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    if frame.get(36..40) == Some(b"VBRI") {
        return Some(Note { frames: be32(50).map(u64::from), ..Note::default() });
    }
    let even = match frame.get(h.note..h.note + 4)? {
        b"Info" => true,
        b"Xing" => false,
        _ => return None,
    };
    let mut note = Note { even, ..Note::default() };
    let flags = be32(h.note + 4)?;
    let mut at = h.note + 8;
    if flags & 1 != 0 {
        note.frames = be32(at).map(u64::from).filter(|n| *n > 0);
        at += 4;
    }
    if flags & 2 != 0 {
        at += 4;
    }
    if flags & 4 != 0 {
        note.table = frame.get(at..at + 100).map(<[u8]>::to_vec);
        at += 100;
    }
    if flags & 8 != 0 {
        at += 4;
    }
    let encoder = frame.get(at).is_some_and(u8::is_ascii_alphabetic);
    if let Some(b) = frame.get(at + 21..at + 24).filter(|_| encoder) {
        note.delay = u64::from(b[0]) << 4 | u64::from(b[1]) >> 4;
        note.padding = u64::from(b[1] & 15) << 8 | u64::from(b[2]);
    }
    Some(note)
}

pub(crate) struct Mp3 {
    window: Window,
    codec: MpaDecoder,
    pub rate: u32,
    first: Head,
    /// Where the first frame with sound is.
    data_at: u64,
    note: Note,
    /// Samples before the song.
    skip: u64,
    /// The number of the next frame in the file.
    index: u64,
    /// The places of frames 0, [`MARK`], and so on, as far as they were seen.
    marks: Vec<u64>,
    /// The number of the frame is counted and not estimated.
    sure: bool,
    /// The frame of the song that comes next.
    pos: u64,
    /// The jump to `pos` is not through.
    torn: bool,
    ready: Vec<f32>,
    damaged: u32,
}

impl Mp3 {
    /// `None` if it is something else.
    pub fn open(reader: Reader) -> Result<Option<Self>, Fault> {
        let mut window = Window::new(reader);
        while window.fill(10)? && window.buf.starts_with(b"ID3") {
            let size = window.buf[6..10].iter().fold(0, |n, b| n << 7 | u64::from(b & 0x7f));
            window.go(window.base + 10 + size)?;
        }
        let start = window.base;
        let first = loop {
            if window.base > start + SEARCH || !window.fill(4)? {
                return Ok(None);
            }
            if let Some(h) = head(&window.buf) {
                // Two bytes look like a frame easily. Two frames in a row do not.
                let more = window.fill(h.size + 4)?;
                let next = head(&window.buf[h.size.min(window.buf.len())..]);
                if next.is_some_and(|n| n.kind == h.kind) || (!more && window.buf.len() >= h.size) {
                    break h;
                }
            } else if start == window.base && window.buf[0] != 0 {
                return Ok(None);
            }
            window.drop_front(1);
        };
        let found = note(&window.buf[..first.size], first);
        if found.is_some() {
            window.drop_front(first.size);
        }
        let note = found.unwrap_or(Note { even: true, ..Note::default() });
        let mut params = CodecParameters::new();
        params.for_codec(CODEC_TYPE_MP3).with_sample_rate(first.rate);
        let mut mp3 = Self {
            codec: MpaDecoder::try_new(&params, &DecoderOptions::default())?,
            rate: first.rate,
            first,
            data_at: window.base,
            window,
            skip: if note.delay > 0 { note.delay + DECODER_DELAY } else { 0 },
            note,
            index: 0,
            marks: Vec::new(),
            sure: true,
            pos: 0,
            torn: false,
            ready: Vec::new(),
            damaged: 0,
        };
        mp3.fill()?;
        Ok(Some(mp3))
    }

    pub fn watch(&self) -> Watch {
        self.window.reader.watch()
    }

    /// Bytes of a frame, on average.
    fn average(&self) -> f64 {
        self.first.samples as f64 / 8.0 * f64::from(self.first.kbps) * 1000.0 / f64::from(self.first.rate)
    }

    /// Frames of the song. Only a guess if the encoder left no note.
    pub fn total(&self) -> Option<u64> {
        self.exact().or_else(|| {
            let bytes = self.window.reader.len()?.saturating_sub(self.data_at);
            Some((bytes as f64 / self.average()) as u64 * self.first.samples)
        })
    }

    fn exact(&self) -> Option<u64> {
        let all = self.note.frames? * self.first.samples;
        Some(all.saturating_sub(self.skip + self.note.padding.saturating_sub(DECODER_DELAY)))
    }

    /// Goes to the next frame and tells its size. `None` at the end.
    fn sync(&mut self) -> Result<Option<usize>, Fault> {
        loop {
            if !self.window.fill(4)? {
                return Ok(None);
            }
            if let Some(h) = head(&self.window.buf).filter(|h| h.kind == self.first.kind) {
                if !self.window.fill(h.size)? {
                    return Ok(None);
                }
                // In the middle of nowhere a single header is no proof.
                let more = self.window.fill(h.size + 4)?;
                if !more || head(&self.window.buf[h.size..]).is_some_and(|n| n.kind == h.kind) {
                    self.note.even &= h.kbps == self.first.kbps;
                    if self.sure && self.index == self.marks.len() as u64 * MARK {
                        self.marks.push(self.window.base);
                    }
                    return Ok(Some(h.size));
                }
            }
            self.window.drop_front(1);
        }
    }

    fn fill(&mut self) -> Result<bool, Fault> {
        let end = self.exact();
        while self.ready.is_empty() {
            if end.is_some_and(|t| self.pos >= t) {
                return Ok(false);
            }
            let Some(size) = self.sync()? else { return Ok(false) };
            let packet = Packet::new_from_slice(0, 0, self.first.samples, &self.window.buf[..size]);
            self.window.drop_front(size);
            let start = (self.index * self.first.samples) as i64 - self.skip as i64;
            self.index += 1;
            match self.codec.decode(&packet) {
                Ok(b) => {
                    self.damaged = 0;
                    stereo(&b, &mut self.ready);
                }
                Err(e) => {
                    self.damaged += 1;
                    if self.damaged > DAMAGED {
                        return Err(e.into());
                    }
                    self.ready.resize(self.first.samples as usize * 2, 0.0);
                }
            }
            let early = (self.pos as i64 - start).max(0) as usize * 2;
            self.ready.drain(..early.min(self.ready.len()));
            if let Some(end) = end {
                self.ready.truncate((end - self.pos) as usize * 2);
            }
        }
        Ok(true)
    }

    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, Fault> {
        if self.torn {
            self.seek(self.pos)?;
        }
        if !self.fill()? {
            return Ok(false);
        }
        self.pos += self.ready.len() as u64 / 2;
        out.append(&mut self.ready);
        Ok(true)
    }

    pub fn seek(&mut self, target: u64) -> Result<(), Fault> {
        self.ready.clear();
        self.pos = target;
        if self.exact().is_some_and(|t| target >= t) {
            return Ok(());
        }
        self.torn = true;
        let wanted = ((target + self.skip) / self.first.samples).saturating_sub(RUN_UP);
        let mark = (wanted / MARK).min(self.marks.len().saturating_sub(1) as u64);
        let known = self.marks.get(mark as usize).copied().unwrap_or(self.data_at);
        let len = self.window.reader.len();
        let near = wanted < (mark + 2) * MARK;
        match len {
            None => {
                self.window.go(known)?;
                (self.index, self.sure) = (mark * MARK, true);
                while self.index < wanted {
                    let Some(size) = self.sync()? else { break };
                    self.window.drop_front(size);
                    self.index += 1;
                }
            }
            Some(len) if near || (!self.note.even && self.window.reader.holds(known, len)) => {
                // Counted from the last place that is known.
                self.window.go(known)?;
                (self.index, self.sure) = (mark * MARK, true);
                while self.index < wanted {
                    let Some(size) = self.sync()? else { break };
                    self.window.drop_front(size);
                    self.index += 1;
                }
            }
            Some(len) if self.note.even => {
                let average = self.average();
                self.window.go((self.data_at + (wanted as f64 * average) as u64).min(len))?;
                if self.sync()?.is_some() {
                    self.index = ((self.window.base - self.data_at) as f64 / average).round() as u64;
                }
                self.sure = false;
            }
            Some(len) => {
                let part = match self.note.frames {
                    Some(all) => wanted as f64 / all as f64,
                    None => (wanted as f64 * self.average() / (len - self.data_at) as f64).min(1.0),
                };
                let place = match &self.note.table {
                    Some(table) => {
                        let step = ((part * 100.0) as usize).min(99);
                        let (a, b) = (f64::from(table[step]), table.get(step + 1).map_or(256.0, |b| f64::from(*b)));
                        (a + (b - a) * (part * 100.0 - step as f64)) / 256.0
                    }
                    None => part,
                };
                self.window.go(self.data_at + (place * (len - self.data_at) as f64) as u64)?;
                (self.index, self.sure) = (wanted, false);
            }
        }
        self.codec.reset();
        self.fill()?;
        self.torn = false;
        Ok(())
    }
}
