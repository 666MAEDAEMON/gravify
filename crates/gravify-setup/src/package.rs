//! What an update is taken from: a file that people load as well, and a line about it in `feed.json`, signed with the key
//! of the project.
//!
//! The line, [`Manifest`], says which file it is, where in it the program lies, and what both have to look like. On this
//! computer it is kept as a seal: `[manifest, JSON][Ed25519 signature of it, 64][length of the manifest, 4][magic, 8]`.
//!
//! The signature is what counts. Whoever can put a file into a release still cannot make one that is accepted.

use crate::version::{Channel, Version};
use ring::digest::{Context, SHA256};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};

const MAGIC: &[u8; 8] = b"GRVFYUP1";
const SIGNATURE: usize = 64;
const LONGEST_MANIFEST: usize = 16 << 10;
const FORMAT: u32 = 1;
const PRODUCT: &str = "gravify";
/// A program that is larger than this is not ours.
pub const LARGEST: u64 = 300 << 20;
/// The signed lines of a release, one for each platform.
pub const FEED: &str = "feed.json";

/// Which program fits this computer. `None` where nothing is published that could replace the running one.
pub fn platform(appimage: bool) -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x86_64"),
        ("linux", "x86_64") if appimage => Some("linux-x86_64-appimage"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        _ => None,
    }
}

/// Whether `name` is the file of a release that the program for `platform` is taken from.
pub fn is_file_for(platform: &str, name: &str) -> bool {
    match platform {
        "windows-x86_64" => name == "gravify-portable.zip",
        "linux-x86_64" => name.starts_with("gravify-") && name.ends_with("-x86_64-linux.tar.gz"),
        "linux-x86_64-appimage" => name.starts_with("gravify-") && name.ends_with("-x86_64.AppImage"),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Packing {
    /// As in a zip.
    Deflate,
    Gzip,
    None,
}

/// Where in a file the program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub packing: Packing,
    /// The packed bytes.
    pub from: u64,
    pub length: u64,
    /// So many unpacked bytes come before the program.
    pub skip: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub size: u64,
    #[serde(with = "hex")]
    pub sha256: [u8; 32],
}

impl Part {
    pub fn of(bytes: &[u8]) -> Self {
        let mut sum = Context::new(&SHA256);
        sum.update(bytes);
        Self { size: bytes.len() as u64, sha256: finish(sum) }
    }

    /// Whether `from` has exactly these bytes.
    pub fn is(&self, from: &mut impl Read) -> io::Result<bool> {
        Ok(sum(from, self.size)? == *self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    format: u32,
    product: String,
    pub version: Version,
    pub channel: Channel,
    pub platform: String,
    pub commit: String,
    pub file: Part,
    pub place: Place,
    pub program: Part,
}

impl Manifest {
    pub fn new(version: Version, platform: &str, commit: &str, file: Part, place: Place, program: Part) -> Self {
        let channel = Channel::of(&version);
        let (format, product, platform) = (FORMAT, PRODUCT.into(), platform.into());
        Self { format, product, version, channel, platform, commit: commit.into(), file, place, program }
    }

    /// The line for the feed. `sign` makes the signature of the bytes it gets.
    pub fn line(&self, sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE]) -> Line {
        let manifest = serde_json::to_string(self).expect("plain data");
        let signature = hex::write(&sign(manifest.as_bytes()));
        Line { manifest, signature }
    }

    /// Reads a seal and checks its signature.
    pub fn open(seal: &[u8], key: &[u8; 32]) -> Result<Self, Refused> {
        let (rest, magic) = seal.split_last_chunk::<8>().ok_or(Refused::Damaged)?;
        let (rest, length) = rest.split_last_chunk::<4>().ok_or(Refused::Damaged)?;
        let (manifest, signature) = rest.split_last_chunk::<SIGNATURE>().ok_or(Refused::Damaged)?;
        if magic != MAGIC || u32::from_le_bytes(*length) as usize != manifest.len() || manifest.len() > LONGEST_MANIFEST
        {
            return Err(Refused::Damaged);
        }
        UnparsedPublicKey::new(&ED25519, key).verify(manifest, signature).map_err(|_| Refused::NotSigned)?;
        let manifest: Self = serde_json::from_slice(manifest).map_err(|_| Refused::Other)?;
        let known = manifest.format == FORMAT && manifest.product == PRODUCT && manifest.program.size <= LARGEST;
        known.then_some(manifest).ok_or(Refused::Other)
    }

    /// The same, for a certain version and platform.
    pub fn open_for(seal: &[u8], key: &[u8; 32], version: &Version, platform: &str) -> Result<Self, Refused> {
        let manifest = Self::open(seal, key)?;
        let wanted = manifest.version == *version && manifest.platform == platform;
        wanted.then_some(manifest).ok_or(Refused::Other)
    }
}

/// `feed.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    pub version: String,
    pub platforms: BTreeMap<String, Line>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The bytes that were signed.
    manifest: String,
    signature: String,
}

impl Line {
    pub fn seal(&self) -> Result<Vec<u8>, Refused> {
        let signature: [u8; SIGNATURE] = hex::read(&self.signature).ok_or(Refused::Damaged)?;
        let mut seal = self.manifest.clone().into_bytes();
        let length = u32::try_from(seal.len()).map_err(|_| Refused::Damaged)?;
        seal.extend_from_slice(&signature);
        seal.extend_from_slice(&length.to_le_bytes());
        seal.extend_from_slice(MAGIC);
        Ok(seal)
    }
}

impl Feed {
    /// The seal of the program for `platform`.
    pub fn seal(feed: &[u8], platform: &str) -> Result<Vec<u8>, Refused> {
        let feed: Self = serde_json::from_slice(feed).map_err(|_| Refused::Damaged)?;
        feed.platforms.get(platform).ok_or(Refused::Other)?.seal()
    }
}

/// Why an update is not used.
#[derive(Debug)]
pub enum Refused {
    /// Cut off, or changed on the way.
    Damaged,
    /// Not made with the key of the project.
    NotSigned,
    /// Signed, but another version, another program, or for another kind of computer.
    Other,
    Io(io::Error),
}

impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Checks `file` and writes the program that is in it to `out`. Nothing of it may be used when this fails.
pub fn unpack(file: &mut (impl Read + Seek), out: &mut impl Write, manifest: &Manifest) -> Result<(), Refused> {
    let Manifest { file: whole, place, program, .. } = manifest;
    // The packed bytes are checked before anything looks into them.
    file.seek(SeekFrom::Start(0))?;
    if sum(file, whole.size)? != *whole {
        return Err(Refused::Damaged);
    }
    file.seek(SeekFrom::Start(place.from))?;
    let packed = io::BufReader::with_capacity(1 << 16, file.take(place.length));
    let mut out = Summed { out, sum: Context::new(&SHA256), size: 0 };
    let mut copy = |from: &mut dyn Read| -> io::Result<()> {
        io::copy(&mut from.take(place.skip), &mut io::sink())?;
        io::copy(&mut io::BufReader::with_capacity(1 << 20, from.take(program.size)), &mut out)?;
        Ok(())
    };
    match place.packing {
        Packing::Deflate => copy(&mut flate2::bufread::DeflateDecoder::new(packed)),
        Packing::Gzip => copy(&mut flate2::bufread::GzDecoder::new(packed)),
        Packing::None => copy(&mut { packed }),
    }?;
    if (Part { size: out.size, sha256: finish(out.sum) }) != *program {
        return Err(Refused::Damaged);
    }
    Ok(())
}

struct Summed<'a, W> {
    out: &'a mut W,
    sum: Context,
    size: u64,
}

impl<W: Write> Write for Summed<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.out.write(bytes)?;
        self.sum.update(&bytes[..n]);
        self.size += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Of at most `most` bytes and one more, which is enough to see that there are too many.
pub(crate) fn sum(from: &mut impl Read, most: u64) -> io::Result<Part> {
    let mut summed = Summed { out: &mut io::sink(), sum: Context::new(&SHA256), size: 0 };
    let mut from = from.take(most + 1);
    let mut buffer = vec![0; 1 << 20];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(Part { size: summed.size, sha256: finish(summed.sum) }),
            n => summed.write_all(&buffer[..n])?,
        }
    }
}

fn finish(sum: Context) -> [u8; 32] {
    sum.finish().as_ref().try_into().expect("SHA-256 has 32 bytes")
}

pub mod hex {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn read<const N: usize>(text: &str) -> Option<[u8; N]> {
        let mut out = [0; N];
        if text.len() != 2 * N || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(out)
    }

    pub fn write(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(super) fn serialize<S: Serializer>(bytes: &[u8; 32], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&write(bytes))
    }

    pub(super) fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<[u8; 32], D::Error> {
        read(&String::deserialize(from)?).ok_or_else(|| D::Error::custom("not a SHA-256"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::io::Cursor;

    pub(crate) fn key(seed: u8) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
    }

    pub(crate) fn public(seed: u8) -> [u8; 32] {
        key(seed).public_key().as_ref().try_into().unwrap()
    }

    /// A file with `program` in it, and the feed that names it.
    pub(crate) fn made(program: &[u8], version: &str, platform: &str, seed: u8) -> (Vec<u8>, Vec<u8>) {
        let (before, mut file) = (b"PK, and other files", b"PK, and other files".to_vec());
        let mut packed = flate2::write::DeflateEncoder::new(&mut file, flate2::Compression::fast());
        packed.write_all(program).unwrap();
        packed.finish().unwrap();
        let from = before.len() as u64;
        let place = Place { packing: Packing::Deflate, from, length: file.len() as u64 - from, skip: 0 };
        file.extend_from_slice(b"the end of the list");
        let feed = feed(&file, place, program, version, platform, seed);
        (file, feed)
    }

    fn feed(file: &[u8], place: Place, program: &[u8], version: &str, platform: &str, seed: u8) -> Vec<u8> {
        let of = Version::parse(version).unwrap();
        let manifest = Manifest::new(of, platform, "abc", Part::of(file), place, Part::of(program));
        let line = manifest.line(|m| key(seed).sign(m).as_ref().try_into().unwrap());
        serde_json::to_vec(&Feed { version: version.into(), platforms: [(platform.into(), line)].into() }).unwrap()
    }

    fn open((file, feed): &(Vec<u8>, Vec<u8>), version: &str, platform: &str) -> Result<Vec<u8>, Refused> {
        let (mut out, version) = (Vec::new(), Version::parse(version).unwrap());
        let manifest = Manifest::open_for(&Feed::seal(feed, platform)?, &public(1), &version, platform)?;
        unpack(&mut Cursor::new(file), &mut out, &manifest).map(|()| out)
    }

    #[test]
    fn a_file_gives_back_the_program_and_its_seal_checks_it_later() {
        let program = b"program ".repeat(50_000);
        let made = made(&program, "0.2.0", "windows-x86_64", 1);
        assert_eq!(open(&made, "0.2.0", "windows-x86_64").unwrap(), program);
        let manifest = Manifest::open(&Feed::seal(&made.1, "windows-x86_64").unwrap(), &public(1)).unwrap();
        assert!(manifest.program.is(&mut &program[..]).unwrap());
        assert!(!manifest.program.is(&mut &program[1..]).unwrap());
    }

    #[test]
    fn a_program_is_found_in_an_archive_and_in_a_file_that_is_the_program() {
        let program = b"image".repeat(100);
        let place = Place { packing: Packing::None, from: 0, length: program.len() as u64, skip: 0 };
        let image = "linux-x86_64-appimage";
        let as_it_is = (program.clone(), feed(&program, place, &program, "0.2.0", image, 1));
        assert_eq!(open(&as_it_is, "0.2.0", image).unwrap(), program);
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(&[b"another file", &program[..], b"and one more"].concat()).unwrap();
        let file = packed.finish().unwrap();
        let place = Place { packing: Packing::Gzip, from: 0, length: file.len() as u64, skip: 12 };
        let feed = feed(&file, place, &program, "0.2.0", "linux-x86_64", 1);
        assert_eq!(open(&(file, feed), "0.2.0", "linux-x86_64").unwrap(), program);
    }

    #[test]
    fn a_changed_byte_anywhere_is_refused() {
        let (file, feed) = made(&b"program ".repeat(500), "0.2.0", "windows-x86_64", 1);
        let is_bad =
            |file: &[u8], feed: &[u8]| open(&(file.to_vec(), feed.to_vec()), "0.2.0", "windows-x86_64").is_err();
        for at in 0..file.len() {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert!(is_bad(&bad, &feed), "byte {at} of {}", file.len());
        }
        let line: Feed = serde_json::from_slice(&feed).unwrap();
        let seal = line.platforms["windows-x86_64"].seal().unwrap();
        for at in 0..seal.len() {
            let mut bad = seal.clone();
            bad[at] ^= 1;
            assert!(Manifest::open(&bad, &public(1)).is_err(), "byte {at} of the seal");
        }
    }

    #[test]
    fn a_file_or_a_feed_that_was_cut_off_is_refused() {
        let (file, feed) = made(&b"program ".repeat(500), "0.2.0", "windows-x86_64", 1);
        for part in [0, 5, 60, 99] {
            let (some, line) = (file.len() * part / 100, feed.len() * part / 100);
            for bad in [(file[..some].to_vec(), feed.clone()), (file[some + 1..].to_vec(), feed.clone())] {
                assert!(open(&bad, "0.2.0", "windows-x86_64").is_err(), "{part} %");
            }
            assert!(open(&(file.clone(), feed[..line].to_vec()), "0.2.0", "windows-x86_64").is_err(), "{part} %");
        }
    }

    #[test]
    fn another_key_another_version_and_another_platform_are_refused() {
        let program = b"program";
        let foreign = made(program, "0.2.0", "windows-x86_64", 2);
        assert!(matches!(open(&foreign, "0.2.0", "windows-x86_64"), Err(Refused::NotSigned)));
        let ours = made(program, "0.2.0", "windows-x86_64", 1);
        assert!(matches!(open(&ours, "0.3.0", "windows-x86_64"), Err(Refused::Other)));
        assert!(matches!(open(&ours, "0.2.0", "linux-x86_64"), Err(Refused::Other)));
        // The line of one platform under the name of another.
        let feed = String::from_utf8(ours.1).unwrap().replace("{\"windows-x86_64\":", "{\"linux-x86_64\":");
        assert!(matches!(open(&(ours.0, feed.into_bytes()), "0.2.0", "linux-x86_64"), Err(Refused::Other)));
    }

    #[test]
    fn each_platform_takes_one_file_of_a_release() {
        let release = [
            "gravify-setup.exe",
            "gravify-portable.zip",
            "gravify-0.9.0-x86_64-linux.tar.gz",
            "gravify-0.9.0-x86_64.AppImage",
            "gravify-0.9.0-universal-macos.dmg",
            FEED,
        ];
        for (platform, at) in [("windows-x86_64", 1), ("linux-x86_64", 2), ("linux-x86_64-appimage", 3)] {
            let found: Vec<_> = release.iter().filter(|name| is_file_for(platform, name)).collect();
            assert_eq!(found, [&release[at]]);
        }
    }

    #[test]
    fn a_full_disk_is_told_apart_from_a_bad_file() {
        struct Full(usize);
        impl Write for Full {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 = self.0.checked_sub(bytes.len()).ok_or(io::ErrorKind::StorageFull)?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (file, feed) = made(&vec![7; 4 << 20], "0.2.0", "windows-x86_64", 1);
        let manifest = Manifest::open(&Feed::seal(&feed, "windows-x86_64").unwrap(), &public(1)).unwrap();
        let answer = unpack(&mut Cursor::new(file), &mut Full(2 << 20), &manifest);
        assert!(matches!(answer, Err(Refused::Io(e)) if e.kind() == io::ErrorKind::StorageFull));
    }
}
