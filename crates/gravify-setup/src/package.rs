//! The file an update comes in: the packed program, then what it is, signed with the key of the project.
//!
//! `[program, packed][manifest, JSON][Ed25519 signature of the manifest, 64][length of the manifest, 4][magic, 8]`
//!
//! The signature is what counts. Whoever can put a file into a release still cannot make one that is accepted.

use crate::version::{Channel, Version};
use ring::digest::{Context, SHA256};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Seek, SeekFrom, Write};

const MAGIC: &[u8; 8] = b"GRVFYUP1";
const SIGNATURE: usize = 64;
/// After the manifest.
const END: usize = SIGNATURE + 4 + MAGIC.len();
const LONGEST_MANIFEST: usize = 16 << 10;
const FORMAT: u32 = 1;
const PRODUCT: &str = "gravify";
/// A program that is larger than this is not ours.
pub const LARGEST: u64 = 300 << 20;

/// Which program fits this computer. `None` where nothing is published that could replace the running one.
pub fn platform(appimage: bool) -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x86_64"),
        ("linux", "x86_64") if appimage => Some("linux-x86_64-appimage"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        _ => None,
    }
}

/// What the package for `platform` is called in a release.
pub fn file_name(platform: &str) -> String {
    format!("gravify-{platform}.update")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Packing {
    Brotli,
    /// For what is packed already.
    None,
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
    pub packing: Packing,
    pub packed: Part,
    pub program: Part,
}

impl Manifest {
    pub fn new(version: Version, platform: &str, commit: &str, packing: Packing, packed: Part, program: Part) -> Self {
        let channel = Channel::of(&version);
        let (format, product, platform) = (FORMAT, PRODUCT.into(), platform.into());
        Self { format, product, version, channel, platform, commit: commit.into(), packing, packed, program }
    }

    /// What stands behind the packed program. `sign` makes the signature of the bytes it gets.
    pub fn seal(&self, sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE]) -> Vec<u8> {
        let mut seal = serde_json::to_vec(self).expect("plain data");
        let length = seal.len() as u32;
        let signature = sign(&seal);
        seal.extend_from_slice(&signature);
        seal.extend_from_slice(&length.to_le_bytes());
        seal.extend_from_slice(MAGIC);
        seal
    }

    /// Reads the end of a package and checks its signature. Also returns how long the seal is.
    pub fn open(end: &[u8], key: &[u8; 32]) -> Result<(Self, usize), Refused> {
        let (rest, magic) = end.split_last_chunk::<8>().ok_or(Refused::Damaged)?;
        let (rest, length) = rest.split_last_chunk::<4>().ok_or(Refused::Damaged)?;
        let (rest, signature) = rest.split_last_chunk::<SIGNATURE>().ok_or(Refused::Damaged)?;
        let length = u32::from_le_bytes(*length) as usize;
        if magic != MAGIC || length > LONGEST_MANIFEST || length > rest.len() {
            return Err(Refused::Damaged);
        }
        let manifest = &rest[rest.len() - length..];
        UnparsedPublicKey::new(&ED25519, key).verify(manifest, signature).map_err(|_| Refused::NotSigned)?;
        let manifest: Self = serde_json::from_slice(manifest).map_err(|_| Refused::Other)?;
        let known = manifest.format == FORMAT && manifest.product == PRODUCT && manifest.program.size <= LARGEST;
        known.then_some((manifest, length + END)).ok_or(Refused::Other)
    }
}

/// Why a package is not used.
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

/// Checks `package` and writes the program that is in it to `out`. Nothing of it may be used when this fails. Returns
/// the seal, with which the program can be checked again later.
pub fn unpack(
    package: &mut (impl Read + Seek),
    out: &mut impl Write,
    key: &[u8; 32],
    version: &Version,
    platform: &str,
) -> Result<Vec<u8>, Refused> {
    let length = package.seek(SeekFrom::End(0))?;
    let from = length.saturating_sub((LONGEST_MANIFEST + END) as u64);
    package.seek(SeekFrom::Start(from))?;
    let mut end = Vec::new();
    package.read_to_end(&mut end)?;
    let (manifest, seal) = Manifest::open(&end, key)?;
    if manifest.version != *version || manifest.platform != platform {
        return Err(Refused::Other);
    }
    // The packed bytes are checked before anything looks into them.
    package.seek(SeekFrom::Start(0))?;
    let size = manifest.packed.size;
    if length != size + seal as u64 || sum(&mut package.take(size), size)? != manifest.packed {
        return Err(Refused::Damaged);
    }
    package.seek(SeekFrom::Start(0))?;
    let packed = package.take(size);
    let mut out = Summed { out, sum: Context::new(&SHA256), size: 0 };
    match manifest.packing {
        Packing::None => io::copy(&mut io::BufReader::with_capacity(1 << 20, packed), &mut out)?,
        Packing::Brotli => {
            let program = brotli_decompressor::Decompressor::new(packed, 1 << 16);
            io::copy(&mut io::BufReader::with_capacity(1 << 20, program.take(manifest.program.size + 1)), &mut out)?
        }
    };
    if (Part { size: out.size, sha256: finish(out.sum) }) != manifest.program {
        return Err(Refused::Damaged);
    }
    Ok(end.split_off(end.len() - seal))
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

    pub fn read(text: &str) -> Option<[u8; 32]> {
        let mut out = [0; 32];
        if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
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

    pub(crate) fn package(program: &[u8], version: &str, platform: &str, seed: u8) -> Vec<u8> {
        let mut packed = Vec::new();
        let (quality, window) = (5, 22);
        brotli::CompressorReader::new(program, 4096, quality, window).read_to_end(&mut packed).unwrap();
        let version = Version::parse(version).unwrap();
        let (a, b) = (Part::of(&packed), Part::of(program));
        let manifest = Manifest::new(version, platform, "abc", Packing::Brotli, a, b);
        packed.extend(manifest.seal(|m| key(seed).sign(m).as_ref().try_into().unwrap()));
        packed
    }

    fn open(package: &[u8], version: &str, platform: &str) -> Result<Vec<u8>, Refused> {
        let (mut out, version) = (Vec::new(), Version::parse(version).unwrap());
        unpack(&mut Cursor::new(package), &mut out, &public(1), &version, platform).map(|_| out)
    }

    #[test]
    fn a_package_gives_back_the_program_and_a_seal_to_check_it_with() {
        let program = b"program ".repeat(50_000);
        let made = package(&program, "0.2.0", "windows-x86_64", 1);
        assert_eq!(open(&made, "0.2.0", "windows-x86_64").unwrap(), program);
        let version = Version::parse("0.2.0").unwrap();
        let seal = unpack(&mut Cursor::new(&made), &mut Vec::new(), &public(1), &version, "windows-x86_64").unwrap();
        let (manifest, length) = Manifest::open(&seal, &public(1)).unwrap();
        assert_eq!(length, seal.len());
        assert!(manifest.program.is(&mut &program[..]).unwrap());
        assert!(!manifest.program.is(&mut &program[1..]).unwrap());
    }

    #[test]
    fn a_program_that_is_packed_already_is_carried_as_it_is() {
        let program = b"image".repeat(100);
        let (version, part) = (Version::parse("0.2.0").unwrap(), Part::of(&program));
        let manifest = Manifest::new(version, "linux-x86_64-appimage", "abc", Packing::None, part.clone(), part);
        let mut made = program.clone();
        made.extend(manifest.seal(|m| key(1).sign(m).as_ref().try_into().unwrap()));
        assert_eq!(open(&made, "0.2.0", "linux-x86_64-appimage").unwrap(), program);
    }

    #[test]
    fn a_changed_byte_anywhere_is_refused() {
        let made = package(&b"program ".repeat(500), "0.2.0", "windows-x86_64", 1);
        for at in 0..made.len() {
            let mut bad = made.clone();
            bad[at] ^= 1;
            assert!(open(&bad, "0.2.0", "windows-x86_64").is_err(), "byte {at} of {}", made.len());
        }
    }

    #[test]
    fn a_package_that_was_cut_off_is_refused() {
        let made = package(&b"program ".repeat(500), "0.2.0", "windows-x86_64", 1);
        for length in [0, 5, 80, made.len() / 2, made.len() - 1] {
            assert!(open(&made[..length], "0.2.0", "windows-x86_64").is_err(), "{length}");
            // The start is missing, the end is right.
            assert!(open(&made[made.len() - length..], "0.2.0", "windows-x86_64").is_err(), "the last {length}");
        }
    }

    #[test]
    fn another_key_another_version_and_another_platform_are_refused() {
        let program = b"program";
        let made = package(program, "0.2.0", "windows-x86_64", 2);
        assert!(matches!(open(&made, "0.2.0", "windows-x86_64"), Err(Refused::NotSigned)));
        let made = package(program, "0.2.0", "windows-x86_64", 1);
        assert!(matches!(open(&made, "0.3.0", "windows-x86_64"), Err(Refused::Other)));
        assert!(matches!(open(&made, "0.2.0", "linux-x86_64"), Err(Refused::Other)));
    }

    #[test]
    fn a_full_disk_is_told_apart_from_a_bad_package() {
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
        let made = package(&vec![7; 4 << 20], "0.2.0", "windows-x86_64", 1);
        let version = Version::parse("0.2.0").unwrap();
        let answer = unpack(&mut Cursor::new(made), &mut Full(2 << 20), &public(1), &version, "windows-x86_64");
        assert!(matches!(answer, Err(Refused::Io(e)) if e.kind() == io::ErrorKind::StorageFull));
    }
}
