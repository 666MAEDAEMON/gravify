//! Packs and signs what the updater loads. `tools/publish.ps1` calls it. Nothing here uses the network.

mod licenses;

use gravify_setup::package::{file_name, hex, unpack, Manifest, Packing, Part};
use gravify_setup::{Version, PUBLIC_KEY};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "gravify-release key
    Makes the key of the project, unless there is one, and writes its public half into the sources.
gravify-release pack <version> <commit> <platform> <program> <folder for the package>
    Platforms: windows-x86_64, linux-x86_64, linux-x86_64-appimage.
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
        ["pack", version, commit, platform, program, out] => {
            pack(version, commit, platform, Path::new(program), Path::new(out))
        }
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

fn pack(version: &str, commit: &str, platform: &str, program: &Path, out: &Path) -> Result<()> {
    let (pair, public) = read_key(&keys()?)?;
    if public != PUBLIC_KEY {
        return Err("The sources have another public key. Nobody could install this.".into());
    }
    let version = Version::parse(version).ok_or("That is not a version")?;
    let whole = fs::read(program).map_err(|e| format!("{}: {e}", program.display()))?;
    if !contains(&whole, version.to_string().as_bytes()) && !platform.ends_with("appimage") {
        return Err(format!("{} was not built as {version}", program.display()).into());
    }
    let package = sealed(&version, commit, platform, &whole, |bytes| pair.sign(bytes).as_ref().try_into().unwrap())?;
    // As the updater will do it.
    let mut again = Vec::new();
    unpack(&mut Cursor::new(&package), &mut again, &public, &version, platform).map_err(|e| format!("{e:?}"))?;
    if again != whole {
        return Err("The package does not contain the program".into());
    }
    let at = out.join(file_name(platform));
    fs::write(&at, &package)?;
    let mb = |bytes: &[u8]| bytes.len() as f64 / f64::from(1 << 20);
    println!("{}: {:.1} MB, the program in it has {:.1} MB", at.display(), mb(&package), mb(&whole));
    Ok(())
}

fn contains(whole: &[u8], part: &[u8]) -> bool {
    whole.windows(part.len()).any(|w| w == part)
}

fn sealed(
    version: &Version,
    commit: &str,
    platform: &str,
    program: &[u8],
    sign: impl FnOnce(&[u8]) -> [u8; 64],
) -> Result<Vec<u8>> {
    // An AppImage is packed inside.
    let packing = if platform.ends_with("appimage") { Packing::None } else { Packing::Brotli };
    let mut package = match packing {
        Packing::None => program.to_vec(),
        Packing::Brotli => {
            let mut packed = Vec::new();
            let params = brotli::enc::BrotliEncoderParams {
                quality: 11,
                lgwin: 24,
                size_hint: program.len(),
                ..Default::default()
            };
            brotli::BrotliCompress(&mut Cursor::new(program), &mut packed, &params)?;
            packed
        }
    };
    let manifest = Manifest::new(version.clone(), platform, commit, packing, Part::of(&package), Part::of(program));
    package.extend(manifest.seal(sign));
    Ok(package)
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
    fn a_package_is_what_the_updater_takes() {
        let dir = tempfile::tempdir().unwrap();
        make_key(dir.path(), &dir.path().join("key.rs")).unwrap();
        let (pair, public) = read_key(dir.path()).unwrap();
        let version = Version::parse("0.2.0-nightly.202612300100").unwrap();
        for platform in ["windows-x86_64", "linux-x86_64-appimage"] {
            let program = b"a program ".repeat(500);
            let sign = |bytes: &[u8]| pair.sign(bytes).as_ref().try_into().unwrap();
            let package = sealed(&version, "abc", platform, &program, sign).unwrap();
            let mut out = Vec::new();
            unpack(&mut Cursor::new(&package), &mut out, &public, &version, platform).unwrap();
            assert_eq!(out, program);
        }
    }
}
