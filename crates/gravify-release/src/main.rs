//! Signs what the updater loads. `tools/publish.ps1` calls it. Nothing here uses the network.

mod licenses;

use gravify_setup::package::{hex, is_file_for, unpack, Feed, Line, Manifest, Packing, Part, Place, FEED};
use gravify_setup::{Version, PUBLIC_KEY};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "gravify-release key
    Makes the key of the project, unless there is one, and writes its public half into the sources.
gravify-release sign <version> <commit> <folder with the files of the release>
    Writes feed.json there: for each platform the file that has its program, signed.
gravify-release licenses [--check]
    Writes THIRD_PARTY.md: every package in the program with the texts of its license. Fails when one has no text or a
    license that does not go together with the GPL. With --check also when the file in the sources is not the same.

The key is in GRAVIFY_RELEASE_KEYS, or in gravify-release-keys in the folder of the user.";
const SEED: &str = "gravify-release-ed25519.seed";
const PUBLIC: &str = "gravify-release-ed25519.pub";
const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../gravify-setup/src/release_key.rs");

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["key"] => keys().and_then(|at| make_key(&at, Path::new(SOURCE))).map(|made| {
            println!(
                "{}",
                if made {
                    "A new key was made. Keep a copy of its folder in a safe place."
                } else {
                    "There is a key already."
                }
            )
        }),
        ["sign", version, commit, at] => sign(version, commit, Path::new(at)),
        ["licenses"] => licenses::write(false),
        ["licenses", "--check"] => licenses::write(true),
        _ => Err(HELP.into()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn keys() -> Result<PathBuf> {
    if let Some(at) = std::env::var_os("GRAVIFY_RELEASE_KEYS") {
        return Ok(at.into());
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("no folder of the user")?;
    Ok(PathBuf::from(home).join("gravify-release-keys"))
}

/// Never replaces a seed: every copy of gravify out there trusts only the first one. Says whether one was made.
fn make_key(at: &Path, source: &Path) -> Result<bool> {
    let seed = at.join(SEED);
    let made = !seed.exists();
    if made {
        if at.join(PUBLIC).exists() {
            return Err("The public key is there, but its seed is gone. Bring it back from the copy.".into());
        }
        let mut bytes = [0; 32];
        SystemRandom::new().fill(&mut bytes).map_err(|_| "no random numbers")?;
        let pair = Ed25519KeyPair::from_seed_unchecked(&bytes).map_err(|_| "the seed was not accepted")?;
        fs::create_dir_all(at)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&seed)?;
        file.write_all(hex::write(&bytes).as_bytes())?;
        file.sync_all()?;
        fs::write(at.join(PUBLIC), hex::write(pair.public_key().as_ref()))?;
    }
    let (_, public) = read_key(at)?;
    let rows: Vec<String> = public.chunks(16).map(|r| r.iter().map(|b| format!("0x{b:02x}, ")).collect()).collect();
    let rows: String = rows.iter().map(|r| format!("    {}\n", r.trim_end())).collect();
    let text = format!(
        "//! Written by `gravify-release key`. Its other half never leaves the computer that makes the releases.\n\n\
         #[rustfmt::skip]\npub const PUBLIC_KEY: [u8; 32] = [\n{rows}];\n"
    );
    if fs::read_to_string(source).ok().as_ref() != Some(&text) {
        fs::write(source, text)?;
    }
    Ok(made)
}

fn read_key(at: &Path) -> Result<(Ed25519KeyPair, [u8; 32])> {
    let read = |name: &str| -> Result<[u8; 32]> {
        let text = fs::read_to_string(at.join(name)).map_err(|e| format!("{name}: {e}"))?;
        Ok(hex::read(text.trim()).ok_or_else(|| format!("{name} is not a key"))?)
    };
    let (seed, public) = (read(SEED)?, read(PUBLIC)?);
    let pair =
        Ed25519KeyPair::from_seed_and_public_key(&seed, &public).map_err(|_| "The two halves of the key differ")?;
    Ok((pair, public))
}

const PLATFORMS: [&str; 3] = ["windows-x86_64", "linux-x86_64", "linux-x86_64-appimage"];

fn sign(version: &str, commit: &str, at: &Path) -> Result<()> {
    let (pair, public) = read_key(&keys()?)?;
    if public != PUBLIC_KEY {
        return Err("The sources have another public key. Nobody could install this.".into());
    }
    let version = Version::parse(version).ok_or("That is not a version")?;
    let names =
        fs::read_dir(at)?.map(|f| Ok(f?.file_name().to_string_lossy().into_owned())).collect::<Result<Vec<_>>>()?;
    let mut feed = Feed { version: version.to_string(), ..Feed::default() };
    for platform in PLATFORMS {
        let found: Vec<_> = names.iter().filter(|name| is_file_for(platform, name)).collect();
        let name = match found[..] {
            [] => {
                println!("{platform}: no file. Its copies stay as they are.");
                continue;
            }
            [name] => name,
            _ => return Err(format!("{platform}: more than one file, {found:?}").into()),
        };
        // The one for Windows has no version in its name. There the program itself is looked at.
        if platform.starts_with("linux") && !name.starts_with(&format!("gravify-{version}-x86_64")) {
            return Err(format!("{name} is not {version}").into());
        }
        let file = fs::read(at.join(name))?;
        let line = signed(&version, commit, platform, &file, &pair).map_err(|e| format!("{name}: {e}"))?;
        // As the updater will do it.
        let manifest = Manifest::open_for(&line.seal().map_err(why)?, &public, &version, platform).map_err(why)?;
        let mut program = Vec::new();
        unpack(&mut Cursor::new(&file), &mut program, &manifest).map_err(why)?;
        if !platform.ends_with("appimage") && !is_built_as(&program, &version) {
            return Err(format!("The program in {name} was not built as {version}").into());
        }
        if platform.starts_with("windows") && fs::read(at.join("gravify-setup.exe"))? != program {
            return Err(format!("gravify-setup.exe is not the program in {name}").into());
        }
        println!("{platform}: {name}");
        feed.platforms.insert(platform.into(), line);
    }
    if feed.platforms.is_empty() {
        return Err("There is nothing to sign".into());
    }
    fs::write(at.join(FEED), serde_json::to_string_pretty(&feed)? + "\n")?;
    Ok(())
}

fn why(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

/// Whether `program` has this version in it, and not that of a nightly build before it.
fn is_built_as(program: &[u8], version: &Version) -> bool {
    let has = |part: String| program.windows(part.len()).any(|w| w == part.as_bytes());
    has(version.to_string()) && (version.is_nightly() || !has(format!("{version}-nightly.20")))
}

fn signed(version: &Version, commit: &str, platform: &str, file: &[u8], pair: &Ed25519KeyPair) -> Result<Line> {
    let (place, program) = match platform {
        "windows-x86_64" => in_zip(file)?,
        "linux-x86_64" => in_tar(file)?,
        _ => (Place { packing: Packing::None, from: 0, length: file.len() as u64, skip: 0 }, Part::of(file)),
    };
    let manifest = Manifest::new(version.clone(), platform, commit, Part::of(file), place, program);
    Ok(manifest.line(|bytes| pair.sign(bytes).as_ref().try_into().expect("a signature has 64 bytes")))
}

fn in_zip(file: &[u8]) -> Result<(Place, Part)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(file))?;
    let is_it = |name: &str| name.replace('\\', "/") == "gravify/gravify.exe";
    let name = zip.file_names().find(|n| is_it(n)).ok_or("there is no program in it")?.to_owned();
    let mut entry = zip.by_name(&name)?;
    let packing = match entry.compression() {
        zip::CompressionMethod::Deflated => Packing::Deflate,
        zip::CompressionMethod::Stored => Packing::None,
        other => return Err(format!("the program is packed as {other}").into()),
    };
    let mut program = Vec::new();
    entry.read_to_end(&mut program)?;
    let place = Place { packing, from: entry.data_start(), length: entry.compressed_size(), skip: 0 };
    Ok((place, Part::of(&program)))
}

fn in_tar(file: &[u8]) -> Result<(Place, Part)> {
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(file).read_to_end(&mut tar)?;
    let text = |field: &[u8]| String::from_utf8_lossy(field).trim_end_matches(['\0', ' ']).to_owned();
    let mut at = 0;
    while let Some(head) = tar.get(at..at + 512).filter(|h| h[0] != 0) {
        let size = usize::from_str_radix(text(&head[124..136]).trim(), 8)?;
        at += 512;
        if matches!(head[156], b'0' | 0)
            && text(&head[..100]).split_once('/').is_some_and(|(_, name)| name == "gravify")
        {
            let program = tar.get(at..at + size).ok_or("it is cut off")?;
            let place = Place { packing: Packing::Gzip, from: 0, length: file.len() as u64, skip: at as u64 };
            return Ok((place, Part::of(program)));
        }
        at += size.next_multiple_of(512);
    }
    Err("there is no program in it".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_made_once_and_only_its_public_half_gets_into_the_sources() {
        let dir = tempfile::tempdir().unwrap();
        let (at, source) = (dir.path().join("keys"), dir.path().join("key.rs"));
        assert!(make_key(&at, &source).unwrap());
        let seed = fs::read_to_string(at.join(SEED)).unwrap();
        let first = fs::read_to_string(&source).unwrap();
        assert!(!make_key(&at, &source).unwrap());
        assert_eq!(
            (fs::read_to_string(at.join(SEED)).unwrap(), fs::read_to_string(&source).unwrap()),
            (seed, first.clone())
        );
        let (_, public) = read_key(&at).unwrap();
        assert!(public.iter().all(|b| first.contains(&format!("0x{b:02x}"))));
        // Half a key is a mistake that somebody has to look at.
        fs::remove_file(at.join(SEED)).unwrap();
        assert!(make_key(&at, &source).is_err());
        assert!(!at.join(SEED).exists());
    }

    #[test]
    fn a_nightly_build_is_not_taken_for_the_release_of_the_same_number() {
        let is = |program: &str, version| is_built_as(program.as_bytes(), &Version::parse(version).unwrap());
        assert!(is("a 0.9.0 b", "0.9.0") && is("0.9.0-nightly.202612301845", "0.9.0-nightly.202612301845"));
        assert!(!is("0.9.0-nightly.202612301845", "0.9.0") && !is("0.8.0", "0.9.0"));
        assert!(!is("0.9.0-nightly.202612301845", "0.9.0-nightly.202612301846"));
    }

    #[test]
    fn the_program_is_found_in_every_file_of_a_release() {
        let dir = tempfile::tempdir().unwrap();
        make_key(dir.path(), &dir.path().join("key.rs")).unwrap();
        let (pair, public) = read_key(dir.path()).unwrap();
        let version = Version::parse("0.2.0-nightly.202612300100").unwrap();
        let program = b"a program ".repeat(500);
        let others = [("gravify/LICENSE", &b"words"[..]), ("gravify/gravify.exe", &program), ("gravify/portable", b"")];
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in others {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        let zip = zip.finish().unwrap().into_inner();
        let mut tar = Vec::new();
        for (name, kind, bytes) in
            [("a/", b'5', &b""[..]), ("a/icons/gravify", b'0', b"a picture"), ("a/gravify", b'0', &program)]
        {
            let mut head = [0; 512];
            head[..name.len()].copy_from_slice(name.as_bytes());
            head[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
            head[156] = kind;
            tar.extend_from_slice(&head);
            tar.extend_from_slice(bytes);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.resize(tar.len() + 1024, 0);
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(&tar).unwrap();
        for (platform, file) in PLATFORMS.into_iter().zip([zip, packed.finish().unwrap(), program.clone()]) {
            let seal = signed(&version, "abc", platform, &file, &pair).unwrap().seal().unwrap();
            let manifest = Manifest::open_for(&seal, &public, &version, platform).unwrap();
            let mut out = Vec::new();
            unpack(&mut Cursor::new(&file), &mut out, &manifest).unwrap();
            assert_eq!(out, program, "{platform}");
        }
        for platform in PLATFORMS {
            assert!(platform.ends_with("appimage") || signed(&version, "abc", platform, b"nothing", &pair).is_err());
        }
    }
}
