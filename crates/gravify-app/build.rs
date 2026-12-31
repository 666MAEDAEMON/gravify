//! Puts the icon, the version and the names into the program file, where Task Manager, Explorer and the taskbar look for
//! them. Written as an object file by hand, so that no resource compiler has to be installed and every linker takes it.

use std::{env, fs, path::PathBuf};

const ICON: &str = "../../assets/icon/gravify.ico";
const LANGUAGE: u32 = 0x409;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=GRAVIFY_BUILD_VERSION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let machine = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => 0x8664,
        Ok("aarch64") => 0xaa64,
        _ => return,
    };
    let version = env::var("GRAVIFY_BUILD_VERSION").or_else(|_| env::var("CARGO_PKG_VERSION")).unwrap();
    let mut things = icons(&fs::read(ICON).expect("the icon of the program"));
    things.push((16, 1, version_info(&version)));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("resources.o");
    fs::write(&out, object(machine, &section(&things))).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// Kind, number and content of a resource, in the order of the first two.
type Thing = (u32, u32, Vec<u8>);

/// Every picture on its own (kind 3) and the list of them (kind 14).
fn icons(file: &[u8]) -> Vec<Thing> {
    let count = u16::from_le_bytes([file[4], file[5]]) as usize;
    let mut group = file[..6].to_vec();
    let mut out = Vec::new();
    for i in 0..count {
        let entry = &file[6 + i * 16..][..16];
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        out.push((3, i as u32 + 1, file[number(12)..][..number(8)].to_vec()));
        group.extend(&entry[..12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    out.push((14, 1, group));
    out
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

/// One node of the version tree: its length, the length of its value, whether that is text, its name, then both.
fn node(name: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let length = if text { value.len() / 2 } else { value.len() };
    let mut out = [[0; 2], (length as u16).to_le_bytes(), u16::from(text).to_le_bytes()].concat();
    out.extend(wide(name));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let length = out.len() as u16;
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

fn version_info(version: &str) -> Vec<u8> {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut numbers = core.split('.').map(|n| n.parse::<u32>().unwrap_or(0)).chain([0; 4]);
    let mut pair = || numbers.next().unwrap() << 16 | numbers.next().unwrap();
    let (high, low) = (pair(), pair());
    let early = if version.contains('-') { 2 } else { 0 };
    let fixed = [0xfeef04bd, 0x10000, high, low, high, low, 0x3f, early, 0x40004, 1, 0, 0, 0u32];
    let fixed: Vec<u8> = fixed.into_iter().flat_map(u32::to_le_bytes).collect();
    let strings: Vec<_> = [
        ("CompanyName", "LoreanXavier"),
        ("FileDescription", "gravify"),
        ("FileVersion", version),
        ("InternalName", "gravify"),
        ("LegalCopyright", "Licensed under GPL-3.0-or-later"),
        ("OriginalFilename", "gravify.exe"),
        ("ProductName", "gravify"),
        ("ProductVersion", version),
    ]
    .into_iter()
    .map(|(name, value)| node(name, &wide(value), true, &[]))
    .collect();
    let strings = node("StringFileInfo", &[], true, &[node("040904B0", &[], true, &strings)]);
    let language = node("Translation", &[0x09, 0x04, 0xb0, 0x04], false, &[]);
    node("VS_VERSION_INFO", &fixed, false, &[strings, node("VarFileInfo", &[], true, &[language])])
}

/// The tree of kinds, numbers and languages, then the contents. Says where the addresses of the contents stand.
fn section(things: &[Thing]) -> (Vec<u8>, Vec<u32>) {
    let mut kinds: Vec<(u32, Vec<&Thing>)> = Vec::new();
    for thing in things {
        match kinds.last_mut().filter(|k| k.0 == thing.0) {
            Some(kind) => kind.1.push(thing),
            None => kinds.push((thing.0, vec![thing])),
        }
    }
    let table = |entries: &[(u32, u32)]| {
        let mut out = vec![0; 14];
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend(entries.iter().flat_map(|(id, to)| [id.to_le_bytes(), to.to_le_bytes()]).flatten());
        out
    };
    const BELOW: u32 = 1 << 31;
    let size = |entries: usize| 16 + 8 * entries as u32;
    let numbers = size(kinds.len());
    let languages = numbers + kinds.iter().map(|k| size(k.1.len())).sum::<u32>();
    let entries = languages + things.len() as u32 * size(1);
    let contents = (entries + things.len() as u32 * 16).next_multiple_of(8);

    let (mut first, mut second, mut at, mut seen) = (Vec::new(), Vec::new(), numbers, 0);
    for (kind, of) in &kinds {
        first.push((*kind, at | BELOW));
        at += size(of.len());
        let rows: Vec<_> =
            of.iter().enumerate().map(|(i, t)| (t.1, (languages + (seen + i as u32) * size(1)) | BELOW)).collect();
        seen += of.len() as u32;
        second.extend(table(&rows));
    }
    let mut out = table(&first);
    out.extend(second);
    for i in 0..things.len() as u32 {
        out.extend(table(&[(LANGUAGE, entries + i * 16)]));
    }
    let (mut addresses, mut data) = (Vec::new(), Vec::new());
    for (_, _, content) in things {
        addresses.push(out.len() as u32);
        let row = [contents + data.len() as u32, content.len() as u32, 0, 0];
        out.extend(row.into_iter().flat_map(u32::to_le_bytes));
        data.extend(content);
        data.resize(data.len().next_multiple_of(8), 0);
    }
    out.resize(contents as usize, 0);
    out.extend(data);
    (out, addresses)
}

/// An object file with that one section. The linker turns the addresses into those of the program.
fn object(machine: u16, (data, addresses): &(Vec<u8>, Vec<u32>)) -> Vec<u8> {
    let start = 20 + 40u32;
    let relocations = start + data.len() as u32;
    let symbols = relocations + addresses.len() as u32 * 10;
    let mut out = Vec::new();
    out.extend(machine.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend([0, symbols, 1].into_iter().flat_map(u32::to_le_bytes));
    out.extend([0; 4]);
    out.extend(b".rsrc\0\0\0");
    out.extend([0, 0, data.len() as u32, start, relocations, 0].into_iter().flat_map(u32::to_le_bytes));
    out.extend((addresses.len() as u16).to_le_bytes());
    out.extend([0; 2]);
    // Initialised data that can be read.
    out.extend(0x4030_0040u32.to_le_bytes());
    out.extend(data);
    let relative: u16 = if machine == 0x8664 { 3 } else { 2 };
    for at in addresses {
        out.extend(at.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(relative.to_le_bytes());
    }
    out.extend(b".rsrc\0\0\0");
    out.extend(0u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend([0, 0, 3, 0]);
    out.extend(4u32.to_le_bytes());
    out
}
